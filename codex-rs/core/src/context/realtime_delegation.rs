use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_protocol::realtime::RealtimeTranscriptRole;

// 文本截断时使用的标记。
const TRUNCATION_MARKER: &str = "…";

// 实时对话委托的来源类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RealtimeDelegationSource {
    Handoff,
    TranscriptTailFlush,
}

// 实时对话委托的数据结构。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RealtimeDelegation<'a> {
    input: &'a str,
    transcript_delta: Option<&'a str>,
    source: RealtimeDelegationSource,
    preserve_transcript: bool,
}

impl<'a> RealtimeDelegation<'a> {
    // 单个字段允许保留的最大字节数。
    pub(crate) const FIELD_BYTES: usize = 4 * 1024;

    /// 渲染并关联相同的字段，避免被省略的转录记录错误地出现在已接受的来源列表中。
    pub(crate) fn from_events(
        input: &str,
        entries: &[(Option<&str>, RealtimeTranscriptRole, &str)],
        source: RealtimeDelegationSource,
        preserve_transcript: bool,
    ) -> Option<(String, Vec<String>)> {
        // 输入和转录记录均为空时，不生成委托内容。
        if input.is_empty() && entries.is_empty() {
            return None;
        }
        // 初始化转录文本、记录范围和转义后的长度。
        let mut transcript = String::new();
        let mut ranges = Vec::new();
        let mut escaped_len = 0;
        for (id, role, text) in entries {
            // 多条转录记录之间使用换行符分隔。
            if !transcript.is_empty() {
                transcript.push('\n');
                escaped_len += 1;
            }
            // 将转录角色转换为对应的文本标识。
            let role = match role {
                RealtimeTranscriptRole::User => "user",
                RealtimeTranscriptRole::Assistant => "assistant",
            };
            // 拼接角色和对应的转录文本。
            let line = format!("{role}: {text}");
            let start = escaped_len;
            escaped_len += escape_xml_text(&line).len();
            transcript.push_str(&line);
            // 保存每条记录在转义文本中的字节范围。
            ranges.push((*id, start..escaped_len));
        }
        // 对完整转录文本进行 XML 转义。
        let escaped_transcript = escape_xml_text(&transcript);
        // 根据是否保留完整转录内容确定有效范围的起始位置。
        let delta_start = if preserve_transcript {
            0
        } else {
            retained_range(&escaped_transcript, Retain::End).start
        };
        // 获取输入保留范围的结束位置。
        let input_end = retained_range(&escaped_transcript, Retain::Start).end;
        // 查找与当前输入内容匹配的最后一条用户转录记录。
        let input_source = entries
            .iter()
            .rfind(|(_, role, text)| {
                *role == RealtimeTranscriptRole::User && text.trim() == input.trim()
            })
            .and_then(|(id, _, _)| *id);
        // 筛选实际保留或与当前输入关联的转录来源 ID。
        let sources = ranges
            .into_iter()
            .filter(|(id, range)| {
                range.end > delta_start
                    || (input.is_empty() && range.start < input_end)
                    || (id.is_some() && *id == input_source)
            })
            .filter_map(|(id, _)| id.map(str::to_string))
            .collect();
        // 输入为空时，使用完整转录文本作为输入内容。
        let input = if input.is_empty() { &transcript } else { input };
        Some((
            // 创建委托实例并渲染为文本，同时返回有效来源列表。
            RealtimeDelegation::new(input, Some(&transcript), source, preserve_transcript)
                .render()
                .into_text()?,
            sources,
        ))
    }

    // 创建实时对话委托实例。
    pub(crate) fn new(
        input: &'a str,
        transcript_delta: Option<&'a str>,
        source: RealtimeDelegationSource,
        preserve_transcript: bool,
    ) -> Self {
        Self {
            input,
            transcript_delta,
            source,
            preserve_transcript,
        }
    }
}

impl ContextualUserFragment for RealtimeDelegation<'_> {
    // 返回实时对话委托的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("realtime_conversation.delegation".to_string())
    }

    // 指定委托内容的角色为 user。
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回委托内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义实时对话委托的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("<realtime_delegation>", "</realtime_delegation>")
    }

    // 将输入内容和转录增量渲染为委托消息。
    fn body(&self) -> ContentItem {
        // 对输入文本进行 XML 转义并限制最大长度。
        let input = escape_xml_text_bounded(self.input, Retain::Start);
        // 根据委托来源生成对应的来源标记。
        let source = match self.source {
            RealtimeDelegationSource::Handoff => "",
            RealtimeDelegationSource::TranscriptTailFlush => {
                "  <source>transcript_tail_flush</source>\n"
            }
        };
        // 存在转录增量时，将其一并添加到委托消息中。
        if let Some(transcript_delta) = self.transcript_delta.filter(|text| !text.is_empty()) {
            // 根据配置决定保留完整转录还是截断保留末尾内容。
            let transcript_delta = if self.preserve_transcript {
                escape_xml_text(transcript_delta)
            } else {
                escape_xml_text_bounded(transcript_delta, Retain::End)
            };
            return input_text(format!(
                "\n{source}  <input>{input}</input>\n  <transcript_delta>{transcript_delta}</transcript_delta>\n"
            ));
        }

        // 没有转录增量时，仅返回输入内容。
        input_text(format!("\n{source}  <input>{input}</input>\n"))
    }
}

// 定义文本截断时保留内容的方向。
#[derive(Clone, Copy)]
enum Retain {
    Start,
    End,
}

// 对 XML 文本进行转义，并根据指定方向限制字节长度。
fn escape_xml_text_bounded(input: &str, retain: Retain) -> String {
    // 首先对原始文本进行 XML 转义。
    let escaped = escape_xml_text(input);
    // 未超过最大长度时直接返回转义结果。
    if escaped.len() <= RealtimeDelegation::FIELD_BYTES {
        return escaped;
    }
    // 获取需要保留的文本范围。
    let range = retained_range(&escaped, retain);
    match retain {
        // 保留开头内容，并在末尾添加截断标记。
        Retain::Start => format!("{}{TRUNCATION_MARKER}", &escaped[range]),
        // 保留末尾内容，并在开头添加截断标记。
        Retain::End => format!("{TRUNCATION_MARKER}{}", &escaped[range]),
    }
}

// 根据保留方向计算符合最大字节限制的文本范围。
fn retained_range(escaped: &str, retain: Retain) -> std::ops::Range<usize> {
    // 文本未超出限制时保留完整内容。
    if escaped.len() <= RealtimeDelegation::FIELD_BYTES {
        return 0..escaped.len();
    }
    // 预留截断标记所占用的字节空间。
    let retained_bytes = RealtimeDelegation::FIELD_BYTES - TRUNCATION_MARKER.len();
    match retain {
        Retain::Start => {
            // 从文本开头计算需要保留的结束位置。
            let mut end = retained_bytes;
            // 调整位置，确保不会截断 UTF-8 字符。
            while !escaped.is_char_boundary(end) {
                end -= 1;
            }
            0..end
        }
        Retain::End => {
            // 从文本末尾反向计算需要保留的起始位置。
            let mut start = escaped.len() - retained_bytes;
            // 调整位置，确保起始位置位于 UTF-8 字符边界。
            while !escaped.is_char_boundary(start) {
                start += 1;
            }
            start..escaped.len()
        }
    }
}

// 转义 XML 文本中的特殊字符，避免破坏 XML 结构。
fn escape_xml_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// 引入实时对话委托相关的单元测试。
#[cfg(test)]
#[path = "realtime_delegation_tests.rs"]
mod tests;