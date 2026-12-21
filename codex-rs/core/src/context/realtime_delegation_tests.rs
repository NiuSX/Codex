use super::*;
use pretty_assertions::assert_eq;

// 验证有界上下文仅将实际保留的事件按原始顺序记录到来源列表中。
#[test]
fn bounded_context_attributes_only_retained_events_in_source_order() {
    let middle = "<&é>".repeat(2048);
    let tail = "new context".repeat(600);
    let entries = [
        (Some("query"), RealtimeTranscriptRole::User, "do the thing"),
        (
            Some("dropped"),
            RealtimeTranscriptRole::Assistant,
            middle.as_str(),
        ),
        (
            Some("tail"),
            RealtimeTranscriptRole::Assistant,
            tail.as_str(),
        ),
    ];
    let (text, sources) = RealtimeDelegation::from_events(
        "do the thing",
        &entries,
        RealtimeDelegationSource::Handoff,
        /*preserve_transcript*/ false,
    )
    .unwrap();
    // 验证来源列表仅包含有效记录，并保持原始顺序。
    assert_eq!(sources, vec!["query", "tail"]);
    // 验证被截断的中间内容未出现在最终文本中。
    assert!(!text.contains("&lt;"));
    // 验证输入内容正确保留。
    assert!(text.contains("<input>do the thing</input>"));
    // 验证最终文本长度受到限制。
    assert!(text.len() < 9 * 1024);
}

// 验证输入为空时，转录回退能够同时保留输入前缀和上下文后缀的来源信息。
#[test]
fn transcript_fallback_attributes_both_the_input_prefix_and_context_suffix() {
    let long = "x".repeat(9000);
    let entries = [
        (Some("first"), RealtimeTranscriptRole::User, "question"),
        (
            Some("middle"),
            RealtimeTranscriptRole::Assistant,
            long.as_str(),
        ),
        (Some("last"), RealtimeTranscriptRole::User, "followup"),
    ];
    let (text, sources) = RealtimeDelegation::from_events(
        "",
        &entries,
        RealtimeDelegationSource::Handoff,
        /*preserve_transcript*/ false,
    )
    .unwrap();
    // 验证来源列表包含输入前缀、中间记录和上下文后缀。
    assert_eq!(sources, vec!["first", "middle", "last"]);
    // 验证输入前缀中的用户问题被正确保留。
    assert!(text.contains("<input>user: question"));
    // 验证转录增量末尾保留了最后一条用户记录。
    assert!(text.contains("user: followup</transcript_delta>"));
}