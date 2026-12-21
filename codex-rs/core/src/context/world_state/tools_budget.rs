//! 在共享字节预算内截断借用的命名空间文本。
//! 字符迭代器在不依赖逐字符表的情况下保留 UTF-8 边界与稳定的输入顺序。
//! 调用方负责处理标题并格式化省略提示。

// 引入有序映射类型
use std::collections::BTreeMap;
// 引入双端队列类型
use std::collections::VecDeque;

// 描述被截断时追加的后缀
pub(super) const DESCRIPTION_TRUNCATION_SUFFIX: &str = "...";

/// 按分组顺序返回完整行，被省略的名称对应 `None`。
/// 预算不含标题；仅在名称溢出时才计入省略提示所需空间。
pub(super) fn truncate_namespace_rows(
    groups: &[(&str, &BTreeMap<String, String>)],
    byte_budget: usize,
    omission_reserve_bytes: usize,
) -> Vec<Option<String>> {
    // 按分组顺序展开所有命名空间条目
    let entries = groups
        .iter()
        .flat_map(|(_, namespaces)| namespaces.iter())
        .map(|(namespace, description)| (namespace.as_str(), description.as_str()))
        .collect::<Vec<_>>();
    // 计算每个条目可保留的描述字节数
    let retained_description_bytes =
        calculate_namespace_row_truncation(&entries, byte_budget, omission_reserve_bytes);
    // 逐条格式化为输出行，None 表示整行省略
    entries
        .into_iter()
        .zip(retained_description_bytes)
        .map(|((namespace, description), retained_description_bytes)| {
            retained_description_bytes.map(|retained_description_bytes| {
                // 无可保留描述时仅输出名称
                if retained_description_bytes == 0 {
                    format!("- {namespace}\n")
                // 描述全部保留时输出完整描述
                } else if retained_description_bytes == description.len() {
                    format!("- {namespace}: {description}\n")
                // 部分保留时按字符边界截断并追加省略后缀
                } else if let Some(prefix_bytes) =
                    retained_description_bytes.checked_sub(DESCRIPTION_TRUNCATION_SUFFIX.len())
                {
                    let prefix = &description[..description.floor_char_boundary(prefix_bytes)];
                    format!("- {namespace}: {prefix}{DESCRIPTION_TRUNCATION_SUFFIX}\n")
                // 后缀都放不下时仅输出名称
                } else {
                    format!("- {namespace}\n")
                }
            })
        })
        .collect()
}

/// 先为所有名称预留空间，再按字符轮转顺序共享描述空间。
/// `None` 表示省略该行；`Some(0)` 保留其名称；`Some(n)` 保留 n 字节描述。
fn calculate_namespace_row_truncation(
    entries: &[(&str, &str)],
    byte_budget: usize,
    omission_reserve_bytes: usize,
) -> Vec<Option<usize>> {
    // 统计所有名称行的字节数
    let total_name_bytes = entries
        .iter()
        .map(|(namespace, _)| "- ".len() + namespace.len() + "\n".len())
        .sum::<usize>();
    // 名称行就超出预算时，按顺序保留能放下的名称，其余省略
    if total_name_bytes > byte_budget {
        let mut remaining_bytes = byte_budget.saturating_sub(omission_reserve_bytes);
        return entries
            .iter()
            .map(|(namespace, _)| {
                let name_only_bytes = "- ".len() + namespace.len() + "\n".len();
                if name_only_bytes <= remaining_bytes {
                    remaining_bytes -= name_only_bytes;
                    Some(0)
                } else {
                    None
                }
            })
            .collect();
    }

    // 扣除名称行后剩余的预算用于描述
    let mut remaining_bytes = byte_budget - total_name_bytes;
    // 统计所有非空描述的总字节数（含 ": " 前缀）
    let total_description_bytes = entries
        .iter()
        .filter(|(_, description)| !description.is_empty())
        .map(|(_, description)| ": ".len() + description.len())
        .sum::<usize>();
    // 描述全部放得下时全部保留
    if total_description_bytes <= remaining_bytes {
        return entries
            .iter()
            .map(|(_, description)| Some(description.len()))
            .collect();
    }

    // 初始时所有条目仅保留名称
    let mut retained_description_bytes = vec![Some(0); entries.len()];
    // 无剩余预算时直接返回
    if remaining_bytes == 0 {
        return retained_description_bytes;
    }
    // 为非空描述构建活动行队列，记录行索引与字符迭代器
    let mut active_rows = VecDeque::with_capacity(entries.len());
    active_rows.extend(
        entries
            .iter()
            .enumerate()
            .filter(|(_, (_, description))| !description.is_empty())
            .map(|(row_index, (_, description))| (row_index, description.char_indices())),
    );
    // 每次访问仅处理一个字符；描述耗尽的或无法容纳前缀的行永久离开队列，
    // 因为剩余预算只会减少
    while let Some((row_index, mut characters)) = active_rows.pop_front() {
        let Some((byte_index, ch)) = characters.next() else {
            continue;
        };
        let character_bytes = ch.len_utf8();
        // 首字符需额外计入 ": " 前缀字节
        let extra_bytes = character_bytes + if byte_index == 0 { ": ".len() } else { 0 };
        if extra_bytes <= remaining_bytes {
            remaining_bytes -= extra_bytes;
            retained_description_bytes[row_index] = Some(byte_index + character_bytes);
            active_rows.push_back((row_index, characters));
        }
    }
    retained_description_bytes
}

// 测试模块：工具预算测试
#[cfg(test)]
#[path = "tools_budget_tests.rs"]
mod tests;