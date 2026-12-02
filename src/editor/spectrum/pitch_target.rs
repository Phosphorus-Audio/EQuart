use super::*;
use crate::pitch::{BASS_MIN_HZ, MAX_HZ, PitchDetectionParams, TargetMode};
use crate::region::FundamentalSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Owner {
    Band(usize),
    Harmonic(usize),
}

impl Owner {
    fn params(self, params: &EquartParams) -> &PitchDetectionParams {
        match self {
            Self::Band(index) => &params.bands[index].pitch.detection,
            Self::Harmonic(index) => &params.regions[index].harmonic.detection,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Handle {
    Minimum,
    Maximum,
    Reference,
    ToleranceLow,
    ToleranceHigh,
}

impl Handle {
    fn param(self, detection: &PitchDetectionParams) -> &FloatParam {
        match self {
            Self::Minimum => &detection.minimum,
            Self::Maximum => &detection.maximum,
            Self::Reference => &detection.reference,
            Self::ToleranceLow | Self::ToleranceHigh => &detection.tolerance,
        }
    }
}

pub(in crate::editor) struct PitchTargetDrag {
    owner: Owner,
    mode: TargetMode,
    handle: Handle,
    origin_x: f32,
    value: f32,
}

impl EquartEditor {
    pub(in crate::editor) fn end_pitch_target_drag(&mut self) {
        if let Some(drag) = self.pitch_target_drag.take()
            && let Some(gui) = &self.gui
        {
            gui.param_setter()
                .end_set_parameter(drag.handle.param(drag.owner.params(&self.params)));
        }
    }

    pub(super) fn draw_pitch_target(&mut self, ui: &mut egui::Ui, plot: &Plot) {
        let selected = if let Some(index) = self.selected_region {
            let region = &self.params.regions[index];
            let harmonic = &region.harmonic;
            (region.enabled.value()
                && harmonic.enabled.value()
                && harmonic.source.value() == FundamentalSource::Tracked)
                .then(|| {
                    let color = if region.bypass.value() || harmonic.bypassed.value() {
                        self.theme.text.muted
                    } else {
                        self.theme.region[index]
                    };
                    (Owner::Harmonic(index), color, "Harmonic")
                })
        } else {
            self.selected
                .filter(|&index| self.params.bands[index].pitch.enabled.value())
                .map(|index| {
                    let band = &self.params.bands[index];
                    let color = if !band.enabled.value() || band.pitch.bypassed.value() {
                        self.theme.text.muted
                    } else {
                        self.theme.band[index]
                    };
                    (Owner::Band(index), color, "F0")
                })
        };

        let focused = ui.input(|input| input.focused && input.pointer.primary_down());
        if self.pitch_target_drag.as_ref().is_some_and(|drag| {
            !focused
                || selected.is_none_or(|(owner, ..)| {
                    owner != drag.owner || owner.params(&self.params).target.value() != drag.mode
                })
        }) {
            self.end_pitch_target_drag();
        }

        let Some((owner, accent, name)) = selected else {
            return;
        };
        let detection = owner.params(&self.params);
        let target = detection.control().target;
        let (low, high) = target.bounds();
        let profile = detection.profile.value();
        let (effective_low, effective_high) = target.for_minimum(profile.minimum()).bounds();
        let rail_y = plot.rect.top() + 51.0;
        let x = |hz| plot.x(hz).min(plot.rect.right() - 8.0);
        let [left, right] = [x(low), x(high)];

        let (handles, label) = match target.mode {
            TargetMode::Auto => return,
            TargetMode::Range => (
                [
                    Some((Handle::Minimum, left, rail_y, "Min")),
                    Some((Handle::Maximum, right, rail_y + 16.0, "Max")),
                    None,
                ],
                format!("{name}  {} – {}", format_hz(low), format_hz(high)),
            ),
            TargetMode::Reference => (
                [
                    Some((Handle::ToleranceLow, left, rail_y + 16.0, "−")),
                    Some((
                        Handle::ToleranceHigh,
                        right,
                        rail_y + if right - left < 23.0 { 32.0 } else { 16.0 },
                        "+",
                    )),
                    Some((Handle::Reference, x(target.reference), rail_y, "Ref")),
                ],
                format!(
                    "{name}  {} ± {:.1} st",
                    format_hz(target.reference),
                    target.tolerance
                ),
            ),
        };

        let painter = ui.painter_at(plot.rect);
        let fill_left = x(effective_low.max(profile.minimum()));
        let fill_right = x(effective_high.min(profile.maximum()));
        if fill_left < fill_right {
            painter.rect_filled(
                Rect::from_x_y_ranges(fill_left..=fill_right, plot.rect.y_range()),
                0.0,
                accent.gamma_multiply(0.11),
            );
        }

        painter.text(
            Pos2::new(left.min(right), rail_y - 12.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            FontId::proportional(11.0),
            accent,
        );

        for (handle, x, y, caption) in handles.into_iter().flatten() {
            let color = Stroke::new(1.0, accent.gamma_multiply(0.58));
            painter.vline(x, plot.rect.y_range(), color);
            let marker = Rect::from_center_size(Pos2::new(x, y), Vec2::new(23.0, 15.0));
            let mut response = ui.interact(
                marker.intersect(plot.rect),
                ui.make_persistent_id(("pitch-target", owner, handle)),
                Sense::click_and_drag(),
            );
            let param = handle.param(detection);

            if self.gui.is_some() {
                response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            }

            painter.rect_filled(marker, 4.0, self.theme.panel.menu);
            painter.rect_stroke(
                marker,
                4.0,
                Stroke::new(
                    1.0,
                    accent.gamma_multiply(if response.hovered() || response.dragged() {
                        1.0
                    } else {
                        0.65
                    }),
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                marker.center(),
                egui::Align2::CENTER_CENTER,
                caption,
                FontId::proportional(9.5),
                accent,
            );

            let (title, text) = match handle {
                Handle::Minimum => (
                    "Pitch range",
                    "Drag to adjust the minimum detection frequency.",
                ),
                Handle::Maximum => (
                    "Pitch range",
                    "Drag to adjust the maximum detection frequency.",
                ),
                Handle::Reference => ("Pitch reference", "Drag to move the reference frequency."),
                Handle::ToleranceLow | Handle::ToleranceHigh => (
                    "Pitch tolerance",
                    "Drag to adjust the allowed distance from the reference, in semitones.",
                ),
            };
            let response = help::tooltip(response, title, text);

            let Some(gui) = &self.gui else { continue };
            let setter = gui.param_setter();
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(origin) = ui.input(|input| input.pointer.press_origin())
            {
                setter.begin_set_parameter(param);
                self.pitch_target_drag = Some(PitchTargetDrag {
                    owner,
                    mode: target.mode,
                    handle,
                    origin_x: origin.x,
                    value: param.value(),
                });
            }

            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(drag) = &self.pitch_target_drag
                && drag.owner == owner
                && drag.handle == handle
                && let Some(pointer) = response.interact_pointer_pos()
            {
                let ratio = plot.hz(pointer.x) / plot.hz(drag.origin_x);
                let shifted_hz = drag.value * ratio;
                let value = match handle {
                    Handle::Minimum => shifted_hz.clamp(BASS_MIN_HZ, detection.maximum.value()),
                    Handle::Maximum => shifted_hz.clamp(detection.minimum.value(), MAX_HZ),
                    Handle::Reference => shifted_hz.clamp(BASS_MIN_HZ, MAX_HZ),
                    Handle::ToleranceLow | Handle::ToleranceHigh => {
                        let direction = if handle == Handle::ToleranceLow {
                            -1.0
                        } else {
                            1.0
                        };
                        let range = param.range();
                        (drag.value + direction * 12.0 * ratio.log2())
                            .clamp(range.unnormalize(0.0), range.unnormalize(1.0))
                    }
                };

                if value != param.value() {
                    setter.set_parameter(param, value);
                }
            }
        }
    }
}
