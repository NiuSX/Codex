#!/usr/bin/env python3
"""
最小可运行的 Ops MCP Server 示例。

覆盖四类能力：
  1) 查询数据       query_devices / query_events
  2) 查询设置       get_config / explain_setting
  3) 修改配置       preview_config_change / apply_config / rollback_config
  4) 启停设备       device_start / device_stop / get_operation

设计要点（生产化请逐条对照 README 第 9.4 节）：
  - 不暴露通用 shell / SQL，只暴露语义化动作
  - 写操作有幂等键 + 乐观锁（expected_version）
  - 干跑与执行分离，预览返回真实 diff
  - 设备 ID 白名单校验，参数边界校验
  - 审计日志 who / what / before / after / result

安装：pip install "mcp>=1.2.0"
运行：python mcp_server_ops.py --profile staging          # stdio，给 Codex 用
自测：python mcp_server_ops.py --selftest
"""

from __future__ import annotations

import argparse
import json
import sys
import time
import uuid
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Literal

# --------------------------------------------------------------------------------------
# 模拟后端：真实项目里替换成 REST / gRPC / DB 调用
# --------------------------------------------------------------------------------------

CONFIG_SPEC: dict[str, dict[str, Any]] = {
    "max_workers": {"default": 8, "type": int, "min": 1, "max": 64,
                    "desc": "并发工作线程数，过高会导致下游限流"},
    "log_level": {"default": "info", "type": str, "enum": ["debug", "info", "warn", "error"],
                  "desc": "日志级别"},
    "retry_limit": {"default": 3, "type": int, "min": 0, "max": 10,
                    "desc": "单次任务最大重试次数"},
}

DEVICE_ALLOWLIST = {"dev-001", "dev-002", "dev-003", "dev-004"}


@dataclass
class Backend:
    profile: str
    version: int = 1
    config: dict[str, Any] = field(default_factory=dict)
    devices: dict[str, dict[str, Any]] = field(default_factory=dict)
    operations: dict[str, dict[str, Any]] = field(default_factory=dict)
    idempotency: dict[str, Any] = field(default_factory=dict)
    audit_path: Path = Path("ops_audit.jsonl")

    def __post_init__(self) -> None:
        self.config = {k: v["default"] for k, v in CONFIG_SPEC.items()}
        self.devices = {
            "dev-001": {"state": "running", "cpu": 37.2, "region": "sh-a", "owner": "team-a"},
            "dev-002": {"state": "stopped", "cpu": 0.0, "region": "sh-a", "owner": "team-a"},
            "dev-003": {"state": "running", "cpu": 91.5, "region": "bj-b", "owner": "team-b"},
            "dev-004": {"state": "fault", "cpu": None, "region": "bj-b", "owner": "team-b"},
        }

    # ---- 审计 ----
    def audit(self, tool: str, args: dict[str, Any], result: Any, ok: bool) -> None:
        rec = {
            "ts": datetime.now(timezone.utc).isoformat(),
            "profile": self.profile,
            "tool": tool,
            "args": {k: ("***" if "token" in k.lower() else v) for k, v in args.items()},
            "ok": ok,
            "result": result if isinstance(result, (str, int, float, bool, type(None))) else "<obj>",
        }
        with self.audit_path.open("a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")


def _err(code: str, message: str, **extra: Any) -> dict[str, Any]:
    """可纠正的错误：告诉模型该怎么改，而不是只给一个失败。"""
    return {"ok": False, "error": {"code": code, "message": message, **extra}}


# --------------------------------------------------------------------------------------
# 工具实现（纯函数，便于自测；MCP 层只做包装）
# --------------------------------------------------------------------------------------

def t_query_devices(be: Backend, state: str | None = None, region: str | None = None,
                    limit: int = 20) -> dict[str, Any]:
    limit = max(1, min(limit, 100))
    rows = []
    for did, info in be.devices.items():
        if state and info["state"] != state:
            continue
        if region and info["region"] != region:
            continue
        rows.append({"device_id": did, **info})
    return {"ok": True, "total": len(rows), "returned": min(len(rows), limit),
            "devices": rows[:limit]}


def t_query_events(be: Backend, device_id: str | None = None, limit: int = 20) -> dict[str, Any]:
    if device_id and device_id not in DEVICE_ALLOWLIST:
        return _err("DEVICE_NOT_FOUND", f"{device_id} 不在允许范围",
                    allowed=sorted(DEVICE_ALLOWLIST))
    limit = max(1, min(limit, 100))
    # 真实实现：查询事件存储；此处返回确定性样例
    events = [{"ts": "2026-11-27T10:00:00Z", "device_id": d, "level": "warn",
               "msg": "cpu 超过阈值"} for d in (device_id or sorted(DEVICE_ALLOWLIST))]
    return {"ok": True, "events": events[:limit], "note": "示例数据，接入真实事件源后替换"}


def t_get_config(be: Backend, key: str | None = None) -> dict[str, Any]:
    if key is None:
        return {"ok": True, "version": be.version,
                "items": [explain(be, k) for k in CONFIG_SPEC]}
    if key not in CONFIG_SPEC:
        return _err("UNKNOWN_KEY", f"未知配置键 {key}", known=sorted(CONFIG_SPEC))
    return {"ok": True, "version": be.version, "item": explain(be, k=key)}


def explain(be: Backend, k: str) -> dict[str, Any]:
    spec = CONFIG_SPEC[k]
    return {
        "key": k,
        "current": be.config[k],
        "default": spec["default"],
        "source": "profile" if be.config[k] != spec["default"] else "default",
        "type": spec["type"].__name__,
        "constraint": {kk: spec[kk] for kk in ("min", "max", "enum") if kk in spec},
        "description": spec["desc"],
    }


def _validate(key: str, value: Any) -> tuple[bool, str]:
    spec = CONFIG_SPEC[key]
    want = spec["type"]
    if not isinstance(value, want) or (want is int and isinstance(value, bool)):
        return False, f"{key} 需要 {want.__name__}，收到 {type(value).__name__}"
    if "min" in spec and value < spec["min"]:
        return False, f"{key} 最小 {spec['min']}，收到 {value}"
    if "max" in spec and value > spec["max"]:
        return False, f"{key} 最大 {spec['max']}，收到 {value}"
    if "enum" in spec and value not in spec["enum"]:
        return False, f"{key} 只允许 {spec['enum']}，收到 {value}"
    return True, ""


def t_preview_config_change(be: Backend, key: str, value: Any) -> dict[str, Any]:
    if key not in CONFIG_SPEC:
        return _err("UNKNOWN_KEY", f"未知配置键 {key}", known=sorted(CONFIG_SPEC))
    ok, msg = _validate(key, value)
    if not ok:
        return _err("INVALID_VALUE", msg)
    old = be.config[key]
    return {
        "ok": True,
        "dry_run": True,
        "key": key,
        "before": old,
        "after": value,
        "diff": f"- {key} = {old!r}\n+ {key} = {value!r}",
        "expected_version": be.version,
        "risk": "high" if key == "max_workers" and value > 32 else "low",
        "next": "确认后调用 apply_config，并带上 expected_version",
    }


def t_apply_config(be: Backend, key: str, value: Any, expected_version: int,
                   idempotency_key: str | None = None, reason: str = "") -> dict[str, Any]:
    idem = idempotency_key or f"apply:{key}:{value}:{expected_version}"
    if idem in be.idempotency:
        return {"ok": True, "idempotent_replay": True, **be.idempotency[idem]}
    if expected_version != be.version:
        return _err("VERSION_CONFLICT",
                    f"配置已被他人修改（期望 v{expected_version}，当前 v{be.version}），请重新读取后再试",
                    current_version=be.version)
    if key not in CONFIG_SPEC:
        return _err("UNKNOWN_KEY", f"未知配置键 {key}", known=sorted(CONFIG_SPEC))
    ok, msg = _validate(key, value)
    if not ok:
        return _err("INVALID_VALUE", msg)
    before = be.config[key]
    be.config[key] = value
    be.version += 1
    payload = {"key": key, "before": before, "after": value, "version": be.version,
               "reason": reason}
    be.idempotency[idem] = payload
    return {"ok": True, "idempotent_replay": False, **payload}


def t_rollback_config(be: Backend, key: str, to_value: Any, reason: str = "") -> dict[str, Any]:
    if key not in CONFIG_SPEC:
        return _err("UNKNOWN_KEY", f"未知配置键 {key}", known=sorted(CONFIG_SPEC))
    ok, msg = _validate(key, to_value)
    if not ok:
        return _err("INVALID_VALUE", msg)
    before = be.config[key]
    be.config[key] = to_value
    be.version += 1
    return {"ok": True, "key": key, "before": before, "after": to_value,
            "version": be.version, "reason": f"rollback: {reason}"}


def _device_action(be: Backend, device_id: str, action: Literal["start", "stop"],
                   force: bool = False, reason: str = "") -> dict[str, Any]:
    if device_id not in DEVICE_ALLOWLIST:
        return _err("DEVICE_NOT_ALLOWED",
                    f"{device_id} 不在操作白名单内", allowed=sorted(DEVICE_ALLOWLIST))
    info = be.devices[device_id]
    want = "running" if action == "start" else "stopped"
    if info["state"] == want:
        return {"ok": True, "already_in_state": want, "device_id": device_id}
    if info["state"] == "fault" and not force:
        return _err("DEVICE_FAULT", f"{device_id} 处于 fault 状态，需要先排障或显式 force=true")
    op_id = f"op-{uuid.uuid4().hex[:8]}"
    be.devices[device_id]["state"] = want
    be.operations[op_id] = {
        "operation_id": op_id, "device_id": device_id, "action": action,
        "status": "succeeded", "submitted_at": datetime.now(timezone.utc).isoformat(),
        "reason": reason,
    }
    return {"ok": True, "operation_id": op_id, "device_id": device_id,
            "from": info["state"], "to": want,
            "next": "需要确认收敛可调用 get_operation，或 query_devices 复查"}


def t_device_start(be: Backend, device_id: str, reason: str = "") -> dict[str, Any]:
    return _device_action(be, device_id, "start", reason=reason)


def t_device_stop(be: Backend, device_id: str, force: bool = False,
                  reason: str = "") -> dict[str, Any]:
    return _device_action(be, device_id, "stop", force=force, reason=reason)


def t_get_operation(be: Backend, operation_id: str) -> dict[str, Any]:
    op = be.operations.get(operation_id)
    if not op:
        return _err("OP_NOT_FOUND", f"未知 operation_id {operation_id}")
    return {"ok": True, **op}


# --------------------------------------------------------------------------------------
# MCP 包装层
# --------------------------------------------------------------------------------------

def build_mcp(be: Backend):
    from mcp.server.fastmcp import FastMCP

    mcp = FastMCP("ops")

    def wrap(tool: str, fn, **kwargs):
        try:
            res = fn(be, **kwargs)
        except Exception as exc:  # 兜底：不要把栈回溯丢给模型
            res = _err("INTERNAL", f"{type(exc).__name__}: {exc}")
        be.audit(tool, kwargs, res, bool(res.get("ok")))
        return res

    @mcp.tool(description="查询设备列表与状态。只读。state 可选 running/stopped/fault。")
    def query_devices(state: str | None = None, region: str | None = None,
                      limit: int = 20) -> dict:
        return wrap("query_devices", t_query_devices, state=state, region=region, limit=limit)

    @mcp.tool(description="查询设备最近事件。只读。device_id 省略则返回全局。")
    def query_events(device_id: str | None = None, limit: int = 20) -> dict:
        return wrap("query_events", t_query_events, device_id=device_id, limit=limit)

    @mcp.tool(description="读取配置。只读。同时返回 current/default/source，key 省略返回全部。")
    def get_config(key: str | None = None) -> dict:
        return wrap("get_config", t_get_config, key=key)

    @mcp.tool(description="配置变更干跑：校验取值并返回 diff，不落盘。修改前必须先调用。")
    def preview_config_change(key: str, value: Any) -> dict:
        return wrap("preview_config_change", t_preview_config_change, key=key, value=value)

    @mcp.tool(description=(
        "应用配置变更。写操作。必须携带 preview 返回的 expected_version（乐观锁），"
        "否则会因版本冲突失败。建议传 reason 说明变更原因。"))
    def apply_config(key: str, value: Any, expected_version: int,
                     idempotency_key: str | None = None, reason: str = "") -> dict:
        return wrap("apply_config", t_apply_config, key=key, value=value,
                    expected_version=expected_version,
                    idempotency_key=idempotency_key, reason=reason)

    @mcp.tool(description="回滚配置到指定值。写操作。仅在变更后验证失败时使用。")
    def rollback_config(key: str, to_value: Any, reason: str = "") -> dict:
        return wrap("rollback_config", t_rollback_config, key=key,
                    to_value=to_value, reason=reason)

    @mcp.tool(description="启动设备。写操作。返回 operation_id，可用 get_operation 查询。")
    def device_start(device_id: str, reason: str = "") -> dict:
        return wrap("device_start", t_device_start, device_id=device_id, reason=reason)

    @mcp.tool(description=(
        "停止设备。写操作、影响面大。fault 状态设备需显式 force=true。"))
    def device_stop(device_id: str, force: bool = False, reason: str = "") -> dict:
        return wrap("device_stop", t_device_stop, device_id=device_id,
                    force=force, reason=reason)

    @mcp.tool(description="查询异步操作状态。只读。")
    def get_operation(operation_id: str) -> dict:
        return wrap("get_operation", t_get_operation, operation_id=operation_id)

    return mcp


# --------------------------------------------------------------------------------------
# 自测
# --------------------------------------------------------------------------------------

def selftest() -> int:
    be = Backend(profile="staging", audit_path=Path("ops_audit_selftest.jsonl"))
    ok = True

    def check(name: str, cond: bool, payload: Any = None) -> None:
        nonlocal ok
        print(("PASS " if cond else "FAIL ") + name)
        if not cond:
            ok = False
            print("      ->", json.dumps(payload, ensure_ascii=False)[:400])

    check("query_devices running",
          t_query_devices(be, state="running")["total"] == 2, t_query_devices(be, state="running"))
    check("unknown config key rejected",
          t_get_config(be, "nope")["ok"] is False, t_get_config(be, "nope"))
    check("invalid value rejected",
          t_preview_config_change(be, "max_workers", 999)["ok"] is False)
    prev = t_preview_config_change(be, "max_workers", 16)
    check("preview returns diff", "diff" in prev and prev["before"] == 8, prev)

    applied = t_apply_config(be, "max_workers", 16, expected_version=prev["expected_version"],
                             reason="capacity test")
    check("apply succeeds", applied["ok"] and applied["after"] == 16, applied)
    replay = t_apply_config(be, "max_workers", 16, expected_version=1,
                            idempotency_key=f"apply:max_workers:16:1")
    check("idempotent replay", replay.get("idempotent_replay") is True, replay)
    conflict = t_apply_config(be, "max_workers", 32, expected_version=1,
                              idempotency_key="unique-2")
    check("version conflict detected", conflict["error"]["code"] == "VERSION_CONFLICT", conflict)

    check("device not allowed", t_device_stop(be, "dev-999")["ok"] is False)
    check("device stop idempotent", t_device_stop(be, "dev-002")["already_in_state"] == "stopped")
    started = t_device_start(be, "dev-002")
    check("device start ok", started["ok"] and started["to"] == "running", started)
    fault = t_device_stop(be, "dev-004")
    check("fault requires force", fault["error"]["code"] == "DEVICE_FAULT", fault)
    forced = t_device_stop(be, "dev-004", force=True)
    check("fault stop with force", forced["ok"], forced)
    check("get_operation", t_get_operation(be, started["operation_id"])["status"] == "succeeded")

    print("\nRESULT:", "ALL PASS" if ok else "HAS FAILURE")
    return 0 if ok else 1


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", default="staging", help="staging|prod，决定后端连接")
    ap.add_argument("--audit", default="ops_audit.jsonl")
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args()

    if args.selftest:
        return selftest()

    be = Backend(profile=args.profile, audit_path=Path(args.audit))
    print(f"[ops-mcp] profile={args.profile} audit={args.audit}", file=sys.stderr)
    build_mcp(be).run()  # 默认 stdio 传输，由 Codex 以子进程方式拉起
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
