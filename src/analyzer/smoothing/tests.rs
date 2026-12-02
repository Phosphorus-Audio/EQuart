use super::*;
use std::hint::black_box;
use std::time::Instant;

const RATES: [f32; 4] = [44_100.0, 48_000.0, 96_000.0, 192_000.0];
const SIZES: [usize; 4] = [2048, 4096, 8192, 16384];
const FREQUENCIES: [f64; 5] = [100.0, 1000.0, 5000.0, 10_000.0, 20_000.0];

#[test]
fn effective_bandwidth_matrix() {
    // area/peak on the sampled filter, measured with a flat input and a centered impulse
    println!("rate,size,hz,half_erb_hz,one_erb_hz,human_hz");
    for rate in RATES {
        for size in SIZES {
            let count = size / 2 + 1;
            let bin_hz = f64::from(rate) / size as f64;
            let mut input = vec![1.0; count];
            let mut output = vec![0.0; count];
            let mut prefix = vec![0.0; count + 1];
            let plans = [1, 6, HUMAN].map(|mode| Smoothing::new(Config { rate, size, mode }));

            for plan in &plans {
                let levels = plan.apply(&input, &mut output, &mut prefix);
                assert!(levels.iter().all(|v| (v - 1.0).abs() < 1e-6));
            }

            for frequency in FREQUENCIES {
                let center = (frequency / bin_hz).round() as usize;
                let center_hz = center as f64 * bin_hz;
                let target = erb(center_hz);
                input.fill(0.0);
                input[center] = 1.0;
                let [half, full, human] = plans.each_ref().map(|plan| {
                    bin_hz / f64::from(plan.apply(&input, &mut output, &mut prefix)[center])
                });

                assert!((half - (target / 2.0).max(bin_hz)).abs() < 0.002);
                assert!((full - target.max(bin_hz)).abs() < 0.002);
                assert!(human >= bin_hz - 0.002);
                if frequency >= 1000.0 {
                    // a wide bin averages the rounded tip and Nyquist clips the tail
                    let upper = if bin_hz > target * 0.5 { 1.30 } else { 1.10 };
                    assert!((0.92..upper).contains(&(human / target)));
                }
                if frequency >= 5000.0 {
                    assert!(full / half > 1.99);
                }

                println!("{rate},{size},{frequency},{half:.2},{full:.2},{human:.2}");
            }
        }
    }
}

#[test]
fn human_kernel_shape() {
    let rate = 48_000.0;
    let size = 16384;
    let count = size / 2 + 1;
    let center = 1707_usize;
    let bin_hz = f64::from(rate) / size as f64;
    let width = erb(center as f64 * bin_hz);
    let plan = Smoothing::new(Config {
        rate,
        size,
        mode: HUMAN,
    });
    let mut input = vec![0.0; count];
    let mut output = vec![0.0; count];
    let mut prefix = vec![0.0; count + 1];

    let mut response = |offset: isize| {
        input.fill(0.0);
        input[center.checked_add_signed(offset).unwrap()] = 1.0;
        f64::from(plan.apply(&input, &mut output, &mut prefix)[center])
    };
    let peak = response(0);
    let mut previous = 1.0;

    for (fraction, expected) in [(0.25, 0.736), (0.5, 0.406), (0.75, 0.199), (1.0, 0.092)] {
        let offset = (fraction * width / bin_hz).round() as isize;
        let measured = response(offset) / peak;
        assert!((measured - response(-offset) / peak).abs() < 1e-6);
        assert!(measured < previous && (measured - expected).abs() < 0.07);
        previous = measured;
    }

    assert_eq!(response((2.1 * width / bin_hz) as isize), 0.0);
}

#[test]
fn plans_share_only_matching_configuration() {
    let human = Smoothing::shared(48_000.0, 4096, HUMAN);
    assert!(Arc::ptr_eq(
        &human,
        &Smoothing::shared(48_000.0, 4096, HUMAN)
    ));
    assert!(!Arc::ptr_eq(
        &human,
        &Smoothing::shared(44_100.0, 4096, HUMAN)
    ));
    assert!(!Arc::ptr_eq(
        &human,
        &Smoothing::shared(48_000.0, 8192, HUMAN)
    ));
    assert!(!Arc::ptr_eq(
        &human,
        &Smoothing::shared(48_000.0, 4096, RAW)
    ));
}

#[test]
#[ignore = "run with --release --ignored --nocapture to measure the local machine"]
fn smoothing_performance() {
    println!("size,mode,mean_us,p99_us,build_mean_us,table_bytes");
    for size in SIZES {
        let count = size / 2 + 1;
        let input: Vec<_> = (0..count)
            .map(|i| ((i % 373) as f32 + 1.0).recip())
            .collect();
        let mut output = vec![0.0; count];
        let mut prefix = vec![0.0; count + 1];

        for (label, mode) in [
            ("raw", RAW),
            ("half", 1),
            ("full", 6),
            ("human", HUMAN),
            ("legacy", 99),
        ] {
            let config = Config {
                rate: 48_000.0,
                size,
                mode,
            };
            let make_plan = |config: Config| {
                if config.mode != 99 {
                    return Smoothing::new(config);
                }

                let bin_hz = f64::from(config.rate) / config.size as f64;
                let bounds = (0..count).map(|i| {
                    let k = i as f64;
                    let half = (0.25 * erb(k * bin_hz) / bin_hz).min(4.0);
                    (
                        (k - half).max(0.0).round() as usize,
                        ((k + half).round() as usize).min(count - 1) + 1,
                    )
                });
                Smoothing {
                    config,
                    kernel: Kernel::Octave(bounds.collect()),
                }
            };
            let plan = make_plan(config);
            let bytes = size_of::<Smoothing>()
                + match &plan.kernel {
                    Kernel::Raw => 0,
                    Kernel::Erb(rows) => size_of_val(rows.as_ref()),
                    Kernel::Human { rows, .. } => size_of_val(rows.as_ref()),
                    Kernel::Octave(bounds) => size_of_val(bounds.as_ref()),
                };
            let build = Instant::now();
            for _ in 0..80 {
                black_box(make_plan(black_box(config)));
            }
            let build_us = build.elapsed().as_secs_f64() * 1e6 / 80.0;

            let mut samples: Vec<_> = (0..500)
                .map(|_| {
                    let start = Instant::now();
                    black_box(plan.apply(black_box(&input), &mut output, &mut prefix));
                    start.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            samples.sort_by(f64::total_cmp);
            let mean = samples.iter().sum::<f64>() / samples.len() as f64;
            let p99 = samples[samples.len() * 99 / 100 - 1];
            println!("{size},{label},{mean:.3},{p99:.3},{build_us:.2},{bytes}");
        }
    }
}
