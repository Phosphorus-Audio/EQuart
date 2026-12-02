#[test]
fn spectrum_frame_rate() {
    use crate::analyzer::{Analyzer, AnalyzerSettings, FRAME_RATES};
    use crate::display_preferences::SpectrumPreferences;

    let params = crate::params::EquartParams::default();
    let mut analyzer = Analyzer::new(48_000.0);

    for rate in [48_000.0, 96_000.0] {
        analyzer.retune(rate);

        for (index, fps) in FRAME_RATES.into_iter().enumerate() {
            analyzer.reset();
            analyzer.apply_settings(AnalyzerSettings::read(
                &params,
                SpectrumPreferences {
                    frame_rate: index as u32,
                    ..Default::default()
                },
            ));

            let hop = rate as usize / fps as usize;
            let before = analyzer.spectrum().1[32];

            for i in 0..hop - 1 {
                let sample = (std::f32::consts::TAU * 375.0 * i as f32 / rate).sin();
                analyzer.ingest([sample; 2]);
            }

            analyzer.refresh();
            assert_eq!(analyzer.spectrum().1[32], before);

            for _ in 0..8 {
                analyzer.ingest([0.0; 2]);
            }

            analyzer.refresh();
            let first = analyzer.spectrum().1[32];
            assert!(first > before);

            for _ in 0..hop - 7 {
                analyzer.ingest([0.0; 2]);
            }

            analyzer.refresh();
            assert_ne!(analyzer.spectrum().1[32], first);
        }
    }
}

#[test]
fn analyser_follows_host_rate() {
    let rate = 96_000.0_f32;
    // Activated at 48 kHz, but the host processes at 96 kHz.
    let mut analyzer = crate::analyzer::Analyzer::new(48_000.0);

    let feed = |analyzer: &mut crate::analyzer::Analyzer, seconds: f32| {
        let block = 512usize;
        let total = (rate * seconds) as usize;
        let mut left = vec![0.0; block];
        let mut right = vec![0.0; block];

        for n in (0..total).step_by(block) {
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                let t = (n + i) as f32 / rate;
                let sample = 0.5 * (std::f32::consts::TAU * 19_000.0 * t).sin();
                *l = sample;
                *r = sample;
            }

            for (&left, &right) in left.iter().zip(&right) {
                analyzer.push([left, right]);
            }
        }
    };

    let at = |analyzer: &crate::analyzer::Analyzer, hz: f32| {
        let (bin_hz, levels) = analyzer.spectrum();
        levels[(hz / bin_hz).round() as usize]
    };

    feed(&mut analyzer, 2.0);
    let before = at(&analyzer, 19_000.0);

    analyzer.retune(rate);
    feed(&mut analyzer, 2.0);
    let after = at(&analyzer, 19_000.0);
    // mapping for half rate should shift tone down, retuned puts it back
    assert!(
        after - before > 15.0,
        "after retune the 19 kHz tone should be back: {before:.1} dB -> {after:.1} dB"
    );
    assert!(
        after > -30.0,
        "after retune the 19 kHz tone should be back, got {after:.1} dB"
    );
}

#[test]
fn quiet_highs_stay_finite() {
    // loud bass used to make f32 boxcar sum round to 0 -> log10(0) = NaN
    let mut analyzer = crate::analyzer::Analyzer::new(48_000.0);

    let mut left = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut seed = 0x9e37_79b9u32;

    for block in 0..400 {
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let hiss = (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * 1e-5;
            let t = (block * 512 + i) as f32 / 48_000.0;
            let sample = 0.9 * (std::f32::consts::TAU * 60.0 * t).sin() + hiss;
            *l = sample;
            *r = sample;
        }
        for (&left, &right) in left.iter().zip(&right) {
            analyzer.push([left, right]);
        }
    }

    let bad: Vec<usize> = analyzer
        .spectrum()
        .1
        .iter()
        .enumerate()
        .filter(|(_, db)| !db.is_finite())
        .map(|(i, _)| i)
        .collect();
    assert!(bad.is_empty(), "non-finite bins: {bad:?}");

    let at = |hz: f32| {
        let (bin_hz, levels) = analyzer.spectrum();
        levels[(hz / bin_hz).round() as usize]
    };
    // quiet -100 dBFS hiss shouldn't collapse to NaN in f32 sum
    assert!(
        at(19_000.0) > -130.0,
        "the quiet bins collapsed towards the floor, got {:.1} dB",
        at(19_000.0)
    );
}

fn smoothing_analyzer(mode: u32) -> crate::analyzer::Analyzer {
    let mut analyzer = crate::analyzer::Analyzer::new(48_000.0);
    analyzer.set_tilt(0);
    analyzer.set_smoothing(mode);
    analyzer
}

fn spectrum_peak(levels: &[f32]) -> usize {
    levels
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap()
        .0
}

#[test]
fn smoothing_switch_updates_existing_frame() {
    let mut analyzer = smoothing_analyzer(8);
    let bin = 426;
    for n in 0..4800 {
        let sample = (std::f64::consts::TAU * bin as f64 * n as f64 / 4096.0).sin() as f32;
        analyzer.ingest([sample; 2]);
    }
    analyzer.refresh();

    let raw = analyzer.spectrum().1.to_vec();
    analyzer.set_frozen(true);
    analyzer.set_smoothing(7);
    let human = analyzer.spectrum().1;
    assert!((8.0..17.0).contains(&(raw[bin] - human[bin])));
    assert!(spectrum_peak(human).abs_diff(bin) < 5);
    assert_eq!(analyzer.hold(), human);
    analyzer.set_smoothing(8);
    assert_eq!(analyzer.spectrum().1, raw);

    analyzer.reset();
    analyzer.set_smoothing(7);
    assert!(analyzer.spectrum().1.iter().all(|db| *db == -240.0));
    for _ in 0..4800 {
        analyzer.push([0.0; 2]);
    }
    assert!(analyzer.spectrum().1.iter().all(|db| *db == -240.0));
}

#[test]
fn smoothing_tones_and_sweep() {
    const MODES: [u32; 4] = [8, 1, 6, 7];
    let tone = |bin: usize, n: usize| {
        (std::f64::consts::TAU * bin as f64 * n as f64 / 4096.0).sin() as f32
    };
    let mut heights = [0.0; 4];
    let center = 426;

    for (index, mode) in MODES.into_iter().enumerate() {
        let mut analyzer = smoothing_analyzer(mode);
        for n in 0..4800 {
            analyzer.push([0.3 * tone(center, n); 2]);
        }

        let levels = analyzer.spectrum().1;
        heights[index] = levels[center];
        if matches!(mode, 7 | 8) {
            assert!(spectrum_peak(levels).abs_diff(center) < 5);
        }

        analyzer.reset();
        for n in 0..4800 {
            analyzer.push([0.3 * (tone(center - 3, n) + tone(center + 3, n)); 2]);
        }

        let levels = analyzer.spectrum().1;
        if mode == 8 {
            assert!(levels[center] < levels[center - 3] - 15.0);
            assert!(levels[center] < levels[center + 3] - 15.0);
        } else {
            assert!(levels[center] > levels[center - 3].max(levels[center + 3]) - 1.0);
        }

        analyzer.reset();
        for n in 0..4800 {
            analyzer.push([0.3 * (tone(center, n) + tone(700, n)); 2]);
        }

        let levels = analyzer.spectrum().1;
        assert!(levels[550] < levels[center].min(levels[700]) - 10.0);

        let mut sweep_error = 0.0_f64;
        for frame in 10..=60 {
            // measure a single Hann window so the display's release does not trail the sweep
            analyzer.reset();
            for n in frame * 800 - 4096..frame * 800 {
                let time = n as f64 / 48_000.0;
                let sample =
                    (std::f64::consts::TAU * (500.0 * time + 4500.0 * time * time)).sin() as f32;
                analyzer.ingest([0.3 * sample; 2]);
            }
            analyzer.refresh();

            let (bin_hz, levels) = analyzer.spectrum();
            let measured = spectrum_peak(levels) as f64 * f64::from(bin_hz);
            let expected = 500.0 + 9000.0 * (frame as f64 / 60.0 - 2048.0 / 48_000.0);
            sweep_error = sweep_error.max((measured - expected).abs());
        }

        let tolerance = match mode {
            8 => 12.0,
            7 => 30.0,
            1 => 250.0,
            _ => 500.0,
        };
        println!("mode {mode}, sweep maximum error: {sweep_error:.1} Hz");
        assert!(sweep_error < tolerance, "mode {mode}: {sweep_error} Hz");
    }

    println!("5 kHz center dB, Raw/half/full/Human: {heights:?}");
    assert!(heights[0] > heights[1] && heights[1] - heights[2] > 2.8);
    assert!((heights[2] - heights[3]).abs() < 0.3);
}

#[test]
fn smoothing_keeps_noise_calibration() {
    let mut analyzers = [8, 1, 6, 7].map(smoothing_analyzer);
    let mut seed = 0x9e37_79b9_u32;
    let mut pink = [0.0_f32; 19];

    for is_pink in [false, true] {
        let mut band_power = [[0.0_f64; 2]; 4];
        let mut neighbor_ripple = [0.0_f64; 4];
        for frame in 0..64 {
            // independent Hann windows keep the white/pink comparison deterministic
            for analyzer in &mut analyzers {
                analyzer.reset();
            }

            for n in 1..=4800_usize {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let white = seed as f32 / u32::MAX as f32 - 0.5;
                let update = (frame * 4800 + n).trailing_zeros() as usize;
                pink[update] = white;
                let sample = if is_pink {
                    (pink.iter().sum::<f32>() + white) * 0.1
                } else {
                    white
                };
                for analyzer in &mut analyzers {
                    analyzer.ingest([sample; 2]);
                }
            }

            for (mode, analyzer) in analyzers.iter_mut().enumerate() {
                analyzer.refresh();
                let levels = analyzer.spectrum().1;
                for (band, bins) in [170..340, 340..680].into_iter().enumerate() {
                    band_power[mode][band] += levels[bins.clone()]
                        .iter()
                        .map(|db| 10.0_f64.powf(f64::from(*db) / 10.0))
                        .sum::<f64>()
                        / bins.len() as f64;
                }
                neighbor_ripple[mode] += levels[170..680]
                    .windows(2)
                    .map(|pair| f64::from(pair[1] - pair[0]).powi(2))
                    .sum::<f64>();
            }
        }

        let changes = band_power.map(|bands| 10.0 * (bands[0] / band_power[0][0]).log10());
        let slopes = band_power.map(|bands| 10.0 * (bands[1] / bands[0]).log10());
        println!("pink={is_pink}, level changes: {changes:?}, dB/oct: {slopes:?}");
        assert!(changes.iter().all(|delta| delta.abs() < 0.25));
        let expected_slope = if is_pink { -3.0 } else { 0.0 };
        assert!(
            slopes
                .iter()
                .all(|slope| (slope - expected_slope).abs() < 0.7)
        );
        assert!(neighbor_ripple[3] < neighbor_ripple[0] * 0.1);
    }
}
