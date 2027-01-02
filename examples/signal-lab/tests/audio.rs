#[test]
fn audio_at_a_review_timecode_reports_the_track_position() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_signal-lab"))
        .args(["--renderer", "cpu", "audio", "at", "00:00:12:26"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report = String::from_utf8(output.stdout).unwrap();
    // Signal Lab runs at 30 fps and its soundtrack starts on frame zero.
    assert!(report.contains("pulse.wav at 12.867s"), "{report}");
}
