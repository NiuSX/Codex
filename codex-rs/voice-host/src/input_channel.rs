//! Mixes validated microphone channels before metering or processing captured audio.
//! Unset selections retain the legacy mix; explicit selections never fall back to other channels.
//! 在计量或处理采集音频之前，对经过校验的麦克风声道进行混合。
//! 未设置选择时保留传统的全声道混合；显式选择绝不会回退到其他声道。

// 标准库：IO、非零 u16
use std::io;
use std::num::NonZeroU16;

// cpal 的样本转换 trait
use cpal::FromSample;
use cpal::Sample;

/// 输入声道选择：保存已校验、已排序、已去重的零基声道索引。
pub(super) struct InputChannel(Vec<usize>);

impl InputChannel {
    /// 构造声道选择：
    /// - `channel` 为 `None` 时选择全部声道（传统混音行为）；
    /// - `channel` 为 `Some` 时使用指定的 1-based 声道列表。
    pub(super) fn new(channel: Option<Vec<NonZeroU16>>, channels: u16) -> io::Result<Self> {
        // 将 1-based 选择转换为 0-based 索引；未指定则选择全部声道
        let mut indices: Vec<_> = channel.map_or_else(
            || (0..usize::from(channels)).collect(),
            |selected| {
                selected
                    .into_iter()
                    .map(|channel| usize::from(channel.get() - 1))
                    .collect()
            },
        );
        // 空选择或索引越界均视为不可用
        if indices.is_empty() || indices.iter().any(|index| *index >= usize::from(channels)) {
            return Err(io::Error::other("selected microphone channels unavailable"));
        }
        // 排序并去重
        indices.sort_unstable();
        indices.dedup();
        Ok(Self(indices))
    }

    /// 从一帧多声道样本中，按选择混合出一个 f32 样本（取所选声道的平均值）。
    pub(super) fn sample<T: Copy>(&self, frame: &[T]) -> f32
    where
        f32: FromSample<T>,
    {
        self.0
            .iter()
            // 将每个选中声道的样本转换为 f32
            .map(|index| f32::from_sample(frame[*index]))
            .sum::<f32>()
            // 除以所选声道数得到平均值
            / self.0.len() as f32
    }
}

#[cfg(test)]
#[path = "input_channel_tests.rs"]
mod tests;