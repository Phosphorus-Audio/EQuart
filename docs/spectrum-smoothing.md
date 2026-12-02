# Spectrum smoothing

The analyzer applies smoothing to the linear power measured by the existing Hann-windowed FFT. Input and output analyzers share the same smoothing plan. The spectrum curve and heatmap consume the resulting display levels after dB conversion, tilt, and the existing timing and hold processing. Raw skips frequency smoothing and retains those display controls.

## ERB bandwidth

The Glasberg–Moore bandwidth in Hz at center frequency `f` is `B(f) = 24.7 × (1 + 0.00437 × f)`. The `1/2 ERB` and `1 ERB` modes use a single rectangular power kernel with full width `B(f)/2` and `B(f)`, respectively. Its equivalent noise bandwidth (ENBW) is the area of the power response divided by its maximum. For an unclipped continuous rectangular response, this equals the full width.

The former two-pass boxcar has a triangular response in the ideal stationary, unclipped case. Its support is twice the single-pass width and its ENBW is one single-pass width. In the old analyzer the widths varied across bins, the boundaries were rounded, and the half-width was capped at four bins. Those details affect the actual discrete response. The new implementation defines the final ERB kernel directly. The octave modes retain their original two-pass algorithm.

## Human (ERB)

Human uses a symmetric rounded-exponential auditory power response, `W(x) = (1 + x) exp(-x)`, where `x` is the absolute offset from the center in scaled Hz. The local frequency scale follows Glasberg–Moore ERB, with a continuous target ENBW of one ERB. The implementation uses 12 shell averages through `x = 8`. A shell average comes from integrating the analytic power response over that shell. Successive shell-height differences express the kernel as a sum of nested boxes, so a single prefix sum evaluates each row with a fixed number of interval reads. The frequency scale is adjusted by the ratio of peak to integral of the approximated kernel. This accounts for the finite support and the averaged central shell.

The kernel uses a local ERB bandwidth on the original Hz grid. It does not rebin to a separate ERB-rate axis. Symmetric roex provides auditory filter skirts with a small, precomputed table and reuses the analyzer's FFT. It does not model level-dependent auditory filtering or masking. TDR Prism's Human smoothing inspired the feature. The algorithms have not been compared by measurement.

## Power and display calibration

ERB and Human integrate over fractional FFT cells of width `sample_rate / fft_size`. They use the physical domain from DC to Nyquist, with half-width endpoint cells. The clipped area normalizes each row to unit sum. A flat input power spectrum therefore has unity gain, including at either edge. Clipping reduces the local ENBW, and bin integration can make a nominal band narrower than one bin indistinguishable from that bin. For a rounded response, bin integration can also reduce the effective peak and widen its sampled ENBW.

A single-bin tone at the center contributes the normalized center coefficient, approximately `bin_hz / ENBW` for a resolved interior kernel. A Hann-windowed audio tone also contributes from neighboring bins. The mean-power display preserves the expected level of white noise relative to Raw at the same FFT size. It deliberately applies no tonal boost, which would raise the noise baseline. An isolated displayed peak can move slightly due to the frequency dependence of bandwidth, bin integration, or edge clipping. Raw retains the original FFT-bin peak when inspecting exact frequencies.

- [Glasberg and Moore, Derivation of auditory filter shapes from notched-noise data](https://www.sciencedirect.com/science/article/pii/037859559090170T)
- [Moore and Glasberg, A new method of calculating auditory excitation patterns and loudness for steady sounds](https://www.sciencedirect.com/science/article/abs/pii/S0378595511002000)
- [TDR Prism manual](https://docs.tokyodawn.net/tdr-prism-manual/)
