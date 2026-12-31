use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use fframes::{
    Frame,
    animation::{Easing, KeyFrame, KeyFramesAnimation},
};

fn sample_timeline(c: &mut Criterion) {
    let mut group = c.benchmark_group("timeline");
    for count in [8, 4096] {
        let track = KeyFramesAnimation::new(
            (0..count)
                .map(|i| KeyFrame {
                    start: i as f32 / 30.0,
                    end: Some((i + 1) as f32 / 30.0),
                    from: i as f32,
                    to: (i + 1) as f32,
                    easing: &Easing::Linear,
                })
                .collect(),
        );
        for (label, index) in [("active", count / 2), ("finished", count)] {
            let frame = Frame::new(index, index, 30);
            group.bench_function(BenchmarkId::new(label, count), |b| {
                b.iter(|| black_box(&frame).animate(black_box(&track)));
            });
        }
    }
    group.finish();
}

criterion_group!(benches, sample_timeline);
criterion_main!(benches);
