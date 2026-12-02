use std::cell::RefCell;
use std::sync::{Arc, Weak};

#[cfg(test)]
mod tests;

pub(super) const HUMAN: usize = 7;
pub(super) const RAW: usize = 8;

const ROEX_EDGES: [f64; 12] = [
    0.125, 0.375, 0.625, 0.875, 1.25, 1.75, 2.25, 3.0, 4.0, 5.0, 6.5, 8.0,
];
const ROEX_STEPS: usize = ROEX_EDGES.len();

fn erb(hz: f64) -> f64 {
    24.7 * (1.0 + 0.00437 * hz)
}

#[derive(Clone, Copy)]
struct Edge {
    index: u16,
    fraction: f32,
}

impl Edge {
    fn new(at: f64) -> Self {
        let index = at.floor();
        Self {
            index: index as u16,
            fraction: (at - index) as f32,
        }
    }

    fn integral(self, prefix: &[f64]) -> f64 {
        let index = usize::from(self.index);
        let left = prefix[index];
        left + f64::from(self.fraction) * (prefix[index + 1] - left)
    }
}

#[derive(Clone, Copy)]
struct Window {
    low: Edge,
    high: Edge,
}

impl Window {
    fn centered(bin: usize, radius: f64, last: usize) -> (Self, f64) {
        // bins represent cells centered on their frequencies, with half cells at DC and Nyquist
        let center = bin as f64 + 0.5;
        let low = (center - radius).max(0.5);
        let high = (center + radius).min(last as f64 + 0.5);
        (
            Self {
                low: Edge::new(low),
                high: Edge::new(high),
            },
            high - low,
        )
    }

    fn integrate(self, prefix: &[f64]) -> f64 {
        self.high.integral(prefix) - self.low.integral(prefix)
    }
}

struct ErbRow {
    window: Window,
    inverse_area: f64,
}

struct HumanRow {
    windows: [Window; ROEX_STEPS],
    inverse_area: f64,
}

enum Kernel {
    Raw,
    Octave(Box<[(usize, usize)]>),
    Erb(Box<[ErbRow]>),
    Human {
        rows: Box<[HumanRow]>,
        weights: [f64; ROEX_STEPS],
    },
}

#[derive(Clone, Copy, PartialEq)]
struct Config {
    rate: f32,
    size: usize,
    mode: usize,
}

pub(super) struct Smoothing {
    config: Config,
    kernel: Kernel,
}

thread_local! {
    // input and output share immutable weights on the editor thread
    static LAST_PLAN: RefCell<Weak<Smoothing>> = const { RefCell::new(Weak::new()) };
}

impl Smoothing {
    pub(super) fn shared(rate: f32, size: usize, mode: usize) -> Arc<Self> {
        let config = Config { rate, size, mode };
        LAST_PLAN.with_borrow_mut(|last| {
            if let Some(plan) = last.upgrade().filter(|plan| plan.config == config) {
                return plan;
            }

            let plan = Arc::new(Self::new(config));
            *last = Arc::downgrade(&plan);
            plan
        })
    }

    fn new(config: Config) -> Self {
        let last = config.size / 2;
        let bin_hz = f64::from(config.rate) / config.size as f64;
        let bandwidth_bins = |bin| erb(bin as f64 * bin_hz) / bin_hz;

        let kernel = match config.mode {
            RAW => Kernel::Raw,
            1 | 6 => {
                let half_width = if config.mode == 1 { 0.25 } else { 0.5 };
                Kernel::Erb(
                    (0..=last)
                        .map(|bin| {
                            let (window, area) =
                                Window::centered(bin, half_width * bandwidth_bins(bin), last);
                            ErbRow {
                                window,
                                inverse_area: area.recip(),
                            }
                        })
                        .collect(),
                )
            }
            HUMAN => {
                // integrate (1 + x) exp(-x) over each shell, then express it as nested boxes
                let tail = |x: f64| (x + 2.0) * (-x).exp();
                let heights: [f64; ROEX_STEPS] = std::array::from_fn(|i| {
                    let low = if i == 0 { 0.0 } else { ROEX_EDGES[i - 1] };
                    let high = ROEX_EDGES[i];
                    (tail(low) - tail(high)) / (high - low)
                });
                let weights = std::array::from_fn(|i| {
                    heights[i] - heights.get(i + 1).copied().unwrap_or(0.0)
                });
                // area divided by peak equals one ERB before bin integration or edge clipping
                let scale = heights[0] / (2.0 * (tail(0.0) - tail(ROEX_EDGES[ROEX_STEPS - 1])));
                let rows = (0..=last)
                    .map(|bin| {
                        let radius_scale = scale * bandwidth_bins(bin);
                        let mut area = 0.0;
                        let windows = std::array::from_fn(|i| {
                            let (window, width) =
                                Window::centered(bin, ROEX_EDGES[i] * radius_scale, last);
                            area += weights[i] * width;
                            window
                        });
                        HumanRow {
                            windows,
                            inverse_area: area.recip(),
                        }
                    })
                    .collect();
                Kernel::Human { rows, weights }
            }
            mode => {
                let octaves = match mode {
                    2 => 1.0 / 24.0,
                    3 => 1.0 / 6.0,
                    4 => 1.0 / 3.0,
                    5 => 1.0,
                    _ => 1.0 / 12.0,
                };
                let ratio = 2.0_f64.powf(octaves * 0.5);
                Kernel::Octave(
                    (0..=last)
                        .map(|bin| {
                            let k = bin as f64;
                            (
                                (k / ratio).round() as usize,
                                ((k * ratio).round() as usize).min(last) + 1,
                            )
                        })
                        .collect(),
                )
            }
        };

        Self { config, kernel }
    }

    pub(super) fn apply<'a>(
        &self,
        raw: &'a [f32],
        smoothed: &'a mut [f32],
        prefix: &mut [f64],
    ) -> &'a [f32] {
        if matches!(self.kernel, Kernel::Raw) {
            return raw;
        }

        prefix_sum(raw, prefix);

        match &self.kernel {
            Kernel::Raw => unreachable!(),
            Kernel::Octave(windows) => {
                for pass in 0..2 {
                    if pass == 1 {
                        prefix_sum(smoothed, prefix);
                    }

                    for (output, &(start, end)) in smoothed.iter_mut().zip(windows) {
                        *output = ((prefix[end] - prefix[start]) / (end - start) as f64) as f32;
                    }
                }
            }
            Kernel::Erb(rows) => {
                for (output, row) in smoothed.iter_mut().zip(rows) {
                    *output = (row.window.integrate(prefix) * row.inverse_area) as f32;
                }
            }
            Kernel::Human { rows, weights } => {
                for (output, row) in smoothed.iter_mut().zip(rows) {
                    let sum: f64 = row
                        .windows
                        .iter()
                        .zip(weights)
                        .map(|(window, weight)| window.integrate(prefix) * weight)
                        .sum();
                    *output = (sum * row.inverse_area) as f32;
                }
            }
        }

        smoothed
    }
}

fn prefix_sum(power: &[f32], prefix: &mut [f64]) {
    let mut sum = 0.0;
    prefix[0] = sum;
    for (output, &value) in prefix[1..].iter_mut().zip(power) {
        sum += f64::from(value);
        *output = sum;
    }
}
