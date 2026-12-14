//! Multichannel capture regression coverage independent of physical hardware.
//! 多声道采集的回归测试覆盖，不依赖物理硬件。

// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;

// 测试：麦克风选择应排除播放声道
#[test]
fn microphone_selection_excludes_playback_channels() {
    // 选择第 1 号声道（1-based），共 16 个声道
    let source = InputChannel::new(
        Some(vec![NonZeroU16::new(/*n*/ 1).unwrap()]),
        /*channels*/ 16,
    )
    .unwrap();
    // 构造输入：第 0 声道为麦克风信号，第 2、3 声道为播放信号
    let mut plugged_in = [0.0_f32; 16];
    plugged_in[0] = 0.25;
    plugged_in[2] = 0.8;
    plugged_in[3] = 0.7;
    // 另一种输入：第 0 声道为 0
    let mut unplugged = plugged_in;
    unplugged[0] = 0.0;
    let captured = [source.sample(&plugged_in), source.sample(&unplugged)];
    // 只应采集第 0 声道，播放声道被排除
    assert_eq!(captured, [0.25, 0.0]);
}

// 测试：选中声道在整数样本转换时不产生衰减
#[test]
fn selected_channel_converts_integer_samples_without_attenuation() {
    // 选择第 2 号声道（1-based），共 2 个声道
    let source = InputChannel::new(
        Some(vec![NonZeroU16::new(/*n*/ 2).unwrap()]),
        /*channels*/ 2,
    )
    .unwrap();
    // 16384 / 32768 = 0.5
    assert_eq!(source.sample(&[0_i16, 16384]), 0.5);
}

// 测试：未指定声道时保留混音行为
#[test]
fn unset_channel_preserves_mixing() {
    // 不指定声道，共 2 个声道 → 混音
    let source = InputChannel::new(/*channel*/ None, /*channels*/ 2).unwrap();
    // (0.25 + 0.75) / 2 = 0.5
    assert_eq!(source.sample(&[0.25_f32, 0.75]), 0.5);
}

// 测试：选择不存在的声道应被拒绝
#[test]
fn unavailable_channel_is_rejected() {
    // 第 17 号声道超出 16 声道范围，应报错
    assert!(
        InputChannel::new(
            Some(vec![NonZeroU16::new(/*n*/ 17).unwrap()]),
            /*channels*/ 16
        )
        .is_err()
    );
    // 声道数为 0 也应报错
    assert!(InputChannel::new(/*channel*/ None, /*channels*/ 0).is_err());
}

// 测试：子集选择只混合选中的输入，并去除重复项
#[test]
fn subset_mixes_only_selected_inputs_and_deduplicates() {
    // 选择声道 2、1、2（含重复项）
    let selection = Some(vec![
        NonZeroU16::new(/*n*/ 2).unwrap(),
        NonZeroU16::new(/*n*/ 1).unwrap(),
        NonZeroU16::new(/*n*/ 2).unwrap(),
    ]);
    let source = InputChannel::new(selection, /*channels*/ 4).unwrap();
    // 去重后混合声道 1 和 2：(0.2 + 0.6) / 2 = 0.4
    assert_eq!(source.sample(&[0.2_f32, 0.6, 0.9, 0.9]), 0.4);
    // 选中声道均为 0 时结果为 0
    assert_eq!(source.sample(&[0.0_f32, 0.0, 0.9, 0.9]), 0.0);
    // 空选择集应报错
    assert!(InputChannel::new(Some(vec![]), /*channels*/ 4).is_err());
    // 选择中包含超出范围的声道（第 5 号，共 4 声道）应报错
    assert!(
        InputChannel::new(
            Some(vec![
                NonZeroU16::new(/*n*/ 1).unwrap(),
                NonZeroU16::new(/*n*/ 5).unwrap()
            ]),
            /*channels*/ 4
        )
        .is_err()
    );
}