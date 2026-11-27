#!/usr/bin/env python3
"""
app-server JSON-RPC 客户端示例（最小可用）。

用途：演示如何从自有系统驱动 Codex —— 握手 → 建线程 → 发一轮 → 消费事件流 → 应答审批。
传输：stdio + 换行分隔 JSON（NDJSON）。也支持 --listen ws://（示例未实现 ws）。

用法：
    python app_server_client.py "查询所有 running 设备并汇总"
    python app_server_client.py --auto-approve "把 max_workers 改成 16 然后读回验证"
    python app_server_client.py --cwd D:/work/ops --sandbox read-only --approval on-request "..."

协议要点：
  - 客户端 → 服务端：initialize / thread/start / turn/start
  - 服务端 → 客户端（需要你回 result）：item/commandExecution/requestApproval、
    item/fileChange/requestApproval、item/tool/requestUserInput、mcpServer/elicitation/request
  - 通知是单向的：turn/started、item/started、item/completed、turn/completed …
"""

from __future__ import annotations

import argparse
import json
import queue
import subprocess
import sys
import threading
from typing import Any

APPROVAL_METHODS = {
    "item/commandExecution/requestApproval",
    "item/fileChange/requestApproval",
}


class AppServerClient:
    def __init__(self, codex_path: str = "codex", auto_approve: bool = False,
                 verbose: bool = True) -> None:
        self.proc = subprocess.Popen(
            [codex_path, "app-server", "--listen", "stdio://"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sys.stderr,
            text=True, encoding="utf-8", bufsize=1,
        )
        self.auto_approve = auto_approve
        self.verbose = verbose
        self._next_id = 0
        self._pending: dict[int, queue.Queue] = {}
        self._lock = threading.Lock()
        self._done = threading.Event()
        threading.Thread(target=self._read_loop, daemon=True).start()

    # ---------------- 传输层 ----------------
    def _send(self, payload: dict[str, Any]) -> None:
        assert self.proc.stdin
        self.proc.stdin.write(json.dumps(payload, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()

    def _read_loop(self) -> None:
        assert self.proc.stdout
        for line in self.proc.stdout:
            line = line.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue
            self._dispatch(msg)
        self._done.set()

    def _dispatch(self, msg: dict[str, Any]) -> None:
        if "method" in msg and "id" in msg:
            self._handle_server_request(msg)
            return
        if "method" in msg:
            self._handle_notification(msg)
            return
        # 响应
        rid = msg.get("id")
        if rid in self._pending:
            self._pending[rid].put(msg)

    def _handle_server_request(self, msg: dict[str, Any]) -> None:
        method = msg["method"]
        params = msg.get("params") or {}
        if method in APPROVAL_METHODS:
            decision = "accept" if self.auto_approve else "decline"
            if self.verbose:
                detail = params.get("command") or params.get("reason") or params.get("itemId")
                print(f"[approval] {method} -> {decision}  {detail}", file=sys.stderr)
            self._send({"jsonrpc": "2.0", "id": msg["id"], "result": {"decision": decision}})
            return
        if method == "item/tool/requestUserInput":
            # 生产环境：把问题转给你的 IM/前端，拿到答案再回填
            print("[requestUserInput]", json.dumps(params, ensure_ascii=False)[:500],
                  file=sys.stderr)
            self._send({"jsonrpc": "2.0", "id": msg["id"], "result": {"answers": {}}})
            return
        print(f"[server-request unsupported] {method}", file=sys.stderr)
        self._send({"jsonrpc": "2.0", "id": msg["id"],
                    "error": {"code": -32601, "message": f"client does not handle {method}"}})

    def _handle_notification(self, msg: dict[str, Any]) -> None:
        method = msg["method"]
        params = msg.get("params") or {}
        if method == "turn/completed":
            if self.verbose:
                print("\n[turn completed]", json.dumps(params.get("usage", {}),
                                                       ensure_ascii=False), file=sys.stderr)
            self._done.set()
            return
        if method == "item/completed":
            item = params.get("item") or {}
            itype = item.get("type")
            if itype == "agentMessage":
                print("\n=== agent ===")
                print(item.get("text", ""))
            elif self.verbose:
                print(f"[item] {itype}", file=sys.stderr)
            return
        if method == "item/started" and self.verbose:
            item = params.get("item") or {}
            print(f"[start] {item.get('type')}", file=sys.stderr)
            return
        if self.verbose and method in {"turn/started", "error", "warning"}:
            print(f"[{method}] {json.dumps(params, ensure_ascii=False)[:300]}", file=sys.stderr)

    # ---------------- 请求层 ----------------
    def request(self, method: str, params: dict[str, Any], timeout: float = 60.0) -> Any:
        with self._lock:
            self._next_id += 1
            rid = self._next_id
            q: queue.Queue = queue.Queue()
            self._pending[rid] = q
        self._send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        try:
            msg = q.get(timeout=timeout)
        except queue.Empty:
            raise TimeoutError(f"{method} 超时（{timeout}s）")
        finally:
            self._pending.pop(rid, None)
        if "error" in msg:
            raise RuntimeError(f"{method} 失败: {msg['error']}")
        return msg.get("result")

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
        finally:
            self.proc.wait(timeout=10)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("prompt", help="发给 Codex 的任务描述")
    ap.add_argument("--codex-path", default="codex")
    ap.add_argument("--cwd", default=".")
    ap.add_argument("--sandbox", default="read-only",
                    choices=["read-only", "workspace-write", "danger-full-access"])
    ap.add_argument("--approval", default="on-request",
                    choices=["untrusted", "on-request", "never", "granular"])
    ap.add_argument("--model", default=None)
    ap.add_argument("--auto-approve", action="store_true",
                    help="自动批准命令执行（仅限隔离环境/只读工具场景）")
    ap.add_argument("--timeout", type=float, default=300.0)
    args = ap.parse_args()

    client = AppServerClient(args.codex_path, auto_approve=args.auto_approve)
    try:
        client.request("initialize", {
            "clientInfo": {"name": "ops_console", "title": "Ops Console", "version": "0.1.0"},
            "capabilities": {"experimentalApi": True},
        })

        thread_params: dict[str, Any] = {
            "cwd": args.cwd,
            "sandbox": args.sandbox,
            "approvalPolicy": args.approval,
        }
        if args.model:
            thread_params["model"] = args.model

        started = client.request("thread/start", thread_params)
        thread_id = started["thread"]["id"]
        print(f"[thread] {thread_id}", file=sys.stderr)

        client.request("turn/start", {
            "threadId": thread_id,
            "input": [{"type": "text", "text": args.prompt}],
        })

        if not client._done.wait(args.timeout):
            print("等待 turn/completed 超时", file=sys.stderr)
            return 2
        return 0
    finally:
        client.close()


if __name__ == "__main__":
    raise SystemExit(main())
