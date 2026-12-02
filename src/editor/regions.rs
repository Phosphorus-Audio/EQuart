use super::*;
use crate::params::FREQUENCY_MAX_HZ;
use crate::region::{HarmonicControl, RegionControl};
use spectrum::Plot;

const REGION_PANEL_WIDTH: f32 = 344.0;

#[derive(Clone, Copy)]
pub(super) enum ConversionDialog {
    BandToRegion { source: usize, destination: usize },
    RegionToBand { source: usize, destination: usize },
}

fn same_float(a: f32, b: f32) -> bool {
    let scale = a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= scale * 1e-5
}

impl EquartEditor {
    pub(super) fn draw_regions(
        &mut self,
        ui: &mut egui::Ui,
        plot: &Plot,
        regions: &[RegionControl],
    ) {
        let painter = ui.painter_at(plot.rect);
        let now = ui.input(|input| input.time);
        let speed = animation::speed(ui.ctx());
        for (row, (index, region)) in regions
            .iter()
            .enumerate()
            .filter(|(_, region)| region.enabled)
            .enumerate()
        {
            let [left_hz, right_hz] = region.bounds();
            let [left, right] = [left_hz, right_hz].map(|hz| plot.x(hz));
            let low_is_left = region.low <= region.high;

            let selected = self.selected_region == Some(index);
            let glow = ui.ctx().animate_value_with_time(
                ui.make_persistent_id(("region-listen-echo", index)),
                f32::from(
                    self.audition_target(now)
                        == Some(crate::engine::audition::Target::Region(index)),
                ),
                speed.duration(0.16),
            );
            let fill: u8 = if region.bypass {
                9
            } else if selected {
                37
            } else {
                22
            };
            let color = if region.bypass {
                self.theme.text.muted
            } else {
                self.theme.region[index]
            };
            let rect = Rect::from_x_y_ranges(left..=right, plot.rect.y_range());
            let alpha = (f32::from(fill) / 255.0).max(0.22 * glow);
            painter.rect_filled(rect, 0.0, color.gamma_multiply(alpha));

            let mid_x = 0.5 * (left + right);
            for (is_left, edge) in [(true, left), (false, right)] {
                let (min_x, max_x) = if right - left < 8.0 {
                    if is_left {
                        (edge - 4.0, mid_x)
                    } else {
                        (mid_x, edge + 4.0)
                    }
                } else {
                    (edge - 4.0, edge + 4.0)
                };

                let edge_rect = Rect::from_x_y_ranges(min_x..=max_x, plot.rect.y_range());

                let edge_resp = ui
                    .interact(
                        edge_rect,
                        ui.make_persistent_id(("spectral-region-edge", index, is_left)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                help::hint(&edge_resp, "Spectral region edge", "Drag to resize the region.");

                if edge_resp.clicked() || edge_resp.drag_started() {
                    self.select_region(index);
                }

                if edge_resp.dragged()
                    && let Some(pos) = edge_resp.interact_pointer_pos()
                    && let Some(gui) = &self.gui
                {
                    let raw_hz = plot
                        .hz(pos.x)
                        .clamp(crate::analyzer::MIN_HZ, FREQUENCY_MAX_HZ);
                    let next_hz = if is_left {
                        raw_hz.min((right_hz / 1.03).max(crate::analyzer::MIN_HZ))
                    } else {
                        raw_hz.max((left_hz * 1.03).min(FREQUENCY_MAX_HZ))
                    };
                    let region_params = &self.params.regions[index];
                    let param = if is_left == low_is_left {
                        &region_params.low
                    } else {
                        &region_params.high
                    };
                    self.set(&gui.param_setter(), param, next_hz);
                }
                let hot = edge_resp.hovered() || edge_resp.dragged();
                let width = if hot || glow > 0.5 { 2.0 } else { 1.0 };
                let ink = if hot { 0.9 } else { 0.4_f32.max(0.85 * glow) };

                painter.vline(edge, rect.y_range(), Stroke::new(width, color.gamma_multiply(ink)));
            }

            let x = ((left + right) * 0.5).clamp(plot.rect.left() + 39.0, plot.rect.right() - 39.0);
            let y = plot.rect.top() + 16.0 + row as f32 * 22.0;
            let chip = Rect::from_center_size(Pos2::new(x, y), Vec2::new(72.0, 19.0));
            let button = ui
                .interact(
                    chip,
                    ui.make_persistent_id(("spectral-region", index)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            help::hint(&button, "Spectral region", "Click to select the region. Drag to move it.");

            if button.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }

            painter.rect_filled(chip, 5.0, self.theme.panel.menu);
            painter.rect_stroke(
                chip,
                5.0,
                Stroke::new(
                    1.0,
                    color.gamma_multiply(if selected {
                        0.9
                    } else {
                        0.4 + 0.4 * hover_amount(&button)
                    }),
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                chip.center(),
                egui::Align2::CENTER_CENTER,
                format!("Region {}", index + 1),
                FontId::proportional(11.0),
                color,
            );

            if button.clicked() || button.secondary_clicked() || button.drag_started() {
                self.select_region(index);
            }

            let drag_id = button.id.with("drag-origin");
            if button.drag_started()
                && let Some(origin) = ui
                    .input(|i| i.pointer.press_origin())
                    .or_else(|| button.interact_pointer_pos())
            {
                ui.data_mut(|d| d.insert_temp(drag_id, (origin.x, left_hz, right_hz)));
            }

            if button.dragged()
                && let Some((start_x, start_low, start_high)) =
                    ui.data(|d| d.get_temp::<(f32, f32, f32)>(drag_id))
                && let Some(pos) = button.interact_pointer_pos()
                && let Some(gui) = &self.gui
            {
                let ratio = (start_high / start_low).max(1.03);
                let scale = (plot.max_hz / crate::analyzer::MIN_HZ)
                    .powf((pos.x - start_x) / plot.rect.width().max(1.0));

                let mut next_low = start_low * scale;
                let mut next_high = next_low * ratio;

                if next_low < crate::analyzer::MIN_HZ {
                    next_low = crate::analyzer::MIN_HZ;
                    next_high = (next_low * ratio).min(FREQUENCY_MAX_HZ);
                }

                if next_high > FREQUENCY_MAX_HZ {
                    next_high = FREQUENCY_MAX_HZ;
                    next_low = (next_high / ratio).max(crate::analyzer::MIN_HZ);
                }

                let setter = gui.param_setter();
                let region_params = &self.params.regions[index];

                let (low_param, high_param) = if low_is_left {
                    (&region_params.low, &region_params.high)
                } else {
                    (&region_params.high, &region_params.low)
                };

                self.set(&setter, low_param, next_low);
                self.set(&setter, high_param, next_high);
            }
            button.context_menu(|ui| {
                if ui.selectable_label(region.bypass, "Bypass").clicked() {
                    if let Some(gui) = &self.gui {
                        self.set(
                            &gui.param_setter(),
                            &self.params.regions[index].bypass,
                            !region.bypass,
                        );
                    }
                    ui.close();
                }
                if ui.button("Delete Region").clicked() {
                    self.delete_region(index);
                    ui.close();
                }
            });
        }
    }

    pub(super) fn place_region(&mut self, hz: f32) {
        let Some(gui) = &self.gui else { return };
        let Some(index) = self.free_region_slot() else {
            return;
        };
        let min = crate::analyzer::MIN_HZ;
        let control = RegionControl {
            enabled: true,
            low: (hz / std::f32::consts::SQRT_2).max(min),
            high: (hz * std::f32::consts::SQRT_2).min(FREQUENCY_MAX_HZ),
            ..Default::default()
        };
        self.write_region(&gui.param_setter(), index, control);
        self.region_conversion_baselines[index] = Some(control);
        self.select_region(index);
    }

    pub(super) fn free_region_slot(&self) -> Option<usize> {
        self.params
            .regions
            .iter()
            .position(|region| !region.enabled.value())
    }

    fn write_region(&self, setter: &ParamSetter<'_>, index: usize, control: RegionControl) {
        let region = &self.params.regions[index];
        self.set(setter, &region.low, control.low);
        self.set(setter, &region.high, control.high);
        self.set(setter, &region.softness, control.softness);
        self.set(setter, &region.gain, control.gain);
        self.set(setter, &region.bypass, control.bypass);

        let res = &region.resonance;
        self.set(setter, &res.enabled, control.resonance.enabled);
        self.set(setter, &res.bypassed, false);
        self.set(setter, &res.depth, control.resonance.depth);
        self.set(setter, &res.threshold, control.resonance.threshold);
        self.set(setter, &res.q, control.resonance.q);
        self.set(setter, &res.attack, control.resonance.attack_ms);
        self.set(setter, &res.release, control.resonance.release_ms);
        self.set(setter, &res.ratio, control.resonance.ratio);
        self.set(setter, &res.smooth, control.resonance.smooth);
        self.set(setter, &res.stereo_link, control.resonance.stereo_link);
        self.set(setter, &res.bias, control.resonance.bias);
        self.write_harmonic(setter, index, control.harmonic);
        self.set(setter, &region.enabled, control.enabled);
    }

    fn write_harmonic(&self, setter: &ParamSetter<'_>, index: usize, control: HarmonicControl) {
        let harmonic = &self.params.regions[index].harmonic;
        self.set(setter, &harmonic.enabled, control.enabled);
        self.set(setter, &harmonic.bypassed, false);
        self.set(setter, &harmonic.mode, control.mode);
        self.set(setter, &harmonic.first, control.first);
        self.set(setter, &harmonic.last, control.last);
        self.set(setter, &harmonic.width, control.width_percent);
        self.set(setter, &harmonic.source, control.source);
        self.set(setter, &harmonic.fixed_hz, control.fixed_hz);
        self.write_pitch_detection(setter, &harmonic.detection, control.detection);
    }

    fn conversion_rate(&self) -> f32 {
        let rate = self.telemetry.sample_rate();
        let rate = if rate > 0.0 { rate } else { 48_000.0 };
        rate * self.params.global.oversampling.value().factor() as f32
    }

    fn band_needs_conversion_confirmation(&self, index: usize) -> bool {
        let current = self.control(index);
        let baseline = self.band_conversion_baselines[index].unwrap_or_default();
        !Self::same_band_core(current, baseline)
            || modifiers::Modifier::BAND
                .iter()
                .any(|modifier| modifier.attached(&self.params.band(index)))
    }

    fn region_needs_conversion_confirmation(&self, index: usize) -> bool {
        let current = self.params.regions[index].control();
        let baseline = self.region_conversion_baselines[index].unwrap_or_default();
        !Self::same_region_core(current, baseline)
            || modifiers::Modifier::REGION
                .iter()
                .any(|modifier| modifier.attached_to_region(&self.params.regions[index]))
    }

    fn same_band_core(a: BandControl, b: BandControl) -> bool {
        a.enabled == b.enabled
            && same_float(a.frequency, b.frequency)
            && same_float(a.gain, b.gain)
            && same_float(a.q, b.q)
            && a.kind == b.kind
            && a.slope == b.slope
            && a.channel == b.channel
    }

    fn same_region_core(a: RegionControl, b: RegionControl) -> bool {
        a.enabled == b.enabled
            && a.bypass == b.bypass
            && same_float(a.low, b.low)
            && same_float(a.high, b.high)
            && same_float(a.softness, b.softness)
            && same_float(a.gain, b.gain)
    }

    pub(super) fn request_band_to_region(&mut self, index: usize, destination: usize) {
        if self.band_needs_conversion_confirmation(index) {
            self.conversion_dialog = Some(ConversionDialog::BandToRegion {
                source: index,
                destination,
            });
        } else {
            self.convert_band_to_region(index, destination);
        }
    }

    pub(super) fn request_region_to_band(&mut self, index: usize, destination: usize) {
        if self.region_needs_conversion_confirmation(index) {
            self.conversion_dialog = Some(ConversionDialog::RegionToBand {
                source: index,
                destination,
            });
        } else {
            self.convert_region_to_band(index, destination);
        }
    }

    pub(super) fn show_conversion_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.conversion_dialog else {
            return;
        };
        let (heading, message) = match dialog {
            ConversionDialog::BandToRegion { .. } => (
                "Switch to Spectral Region?",
                "This Band has edited parameters or modifiers. Core filter settings will be converted, but its modifiers will be discarded.",
            ),
            ConversionDialog::RegionToBand { .. } => (
                "Switch to Band?",
                "This Spectral Region has edited parameters or modifiers. Core settings will be converted, but its modifiers will be discarded.",
            ),
        };
        let modal =
            egui::Modal::new(egui::Id::unique("equart-conversion-dialog")).show(ctx, |ui| {
                ui.heading(heading);
                ui.label(message);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                    ui.button("Continue").clicked()
                })
                .inner
            });

        if modal.inner {
            self.conversion_dialog = None;
            match dialog {
                ConversionDialog::BandToRegion {
                    source,
                    destination,
                } => self.convert_band_to_region(source, destination),
                ConversionDialog::RegionToBand {
                    source,
                    destination,
                } => self.convert_region_to_band(source, destination),
            }
        } else if modal.should_close() {
            self.conversion_dialog = None;
        }
        ctx.request_repaint();
    }

    pub(super) fn convert_band_to_region(&mut self, index: usize, destination: usize) {
        let Some(gui) = &self.gui else { return };
        let setter = gui.param_setter();
        let control = RegionControl::from_band(self.control(index), self.conversion_rate());
        self.reset_band(&setter, index);
        self.band_conversion_baselines[index] = None;
        self.write_region(&setter, destination, control);
        self.region_conversion_baselines[destination] = Some(control);
        self.select_region(destination);
    }

    fn convert_region_to_band(&mut self, index: usize, destination: usize) {
        let Some(gui) = &self.gui else { return };
        let setter = gui.param_setter();
        let control = self.params.regions[index]
            .control()
            .to_band(self.conversion_rate());
        self.reset_region(&setter, index);
        self.region_conversion_baselines[index] = None;
        self.reset_band(&setter, destination);
        let band = self.params.band(destination);
        self.set(&setter, &band.kind, control.kind);
        self.set(&setter, &band.frequency, control.frequency);
        self.set(&setter, &band.gain, control.gain);
        self.set(&setter, &band.q, control.q);
        self.set(&setter, &band.slope, control.slope);
        self.params.mark_placed(destination);
        self.set(&setter, &band.enabled, control.enabled);
        self.band_conversion_baselines[destination] = Some(control);
        self.clear_selection();
        self.pick_only(destination);
    }

    fn select_region(&mut self, index: usize) {
        self.clear_selection();
        if self.params.regions[index].enabled.value() {
            self.selected_region = Some(index);
        } else {
            self.pending_region_selection = Some(index);
        }
    }

    pub(super) fn reveal_pending_region(&mut self) {
        let Some(index) = self.pending_region_selection else {
            return;
        };
        if self.params.regions[index].enabled.value() {
            self.pending_region_selection = None;
            self.selected_region = Some(index);
        }
    }

    pub(super) fn delete_region(&mut self, index: usize) {
        let Some(gui) = &self.gui else { return };
        self.reset_region(&gui.param_setter(), index);
        self.region_conversion_baselines[index] = None;
        self.clear_selection();
    }

    pub(super) fn reset_region(&self, setter: &ParamSetter<'_>, index: usize) {
        let region = &self.params.regions[index];
        self.set(setter, &region.enabled, false);
        self.set(setter, &region.bypass, false);
        self.set(setter, &region.resonance.enabled, false);
        self.set(setter, &region.resonance.bypassed, false);
        self.reset_region_dynamics(setter, index);
        self.write_harmonic(setter, index, HarmonicControl::default());
        self.set(setter, &region.reverse_responses, false);
        for slot in &region.responses {
            self.set(setter, &slot.enabled, false);
            self.set(setter, &slot.bypass, false);
            self.set(setter, &slot.scope, slot.scope.default_plain_value());
            self.set(setter, &slot.source, slot.source.default_plain_value());
            self.set(setter, &slot.target, slot.target.default_plain_value());
            self.set(setter, &slot.curve, slot.curve.default_plain_value());
            self.set(setter, &slot.strength, slot.strength.default_plain_value());
            self.set(
                setter,
                &slot.reference,
                slot.reference.default_plain_value(),
            );
        }
        for param in [
            &region.low,
            &region.high,
            &region.softness,
            &region.gain,
            &region.resonance.depth,
            &region.resonance.threshold,
            &region.resonance.q,
            &region.resonance.attack,
            &region.resonance.release,
            &region.resonance.ratio,
            &region.resonance.smooth,
            &region.resonance.stereo_link,
            &region.resonance.bias,
        ] {
            let default = param.default_plain_value();
            if param.value() != default {
                self.set(setter, param, default);
            }
        }
    }

    pub(super) fn region_panel_rect(&self, canvas: Rect, rate: f32) -> Option<Rect> {
        let index = self.selected_region?;
        let region = &self.params.regions[index];
        let control = region.control();
        if !control.enabled {
            return None;
        }

        let [low, high] = control.bounds();

        let plot = Plot::new(Layout::plot_outer(canvas, self.meter_visible()), rate);

        let has_response = region
            .responses
            .iter()
            .any(|response| response.enabled.value());
        let height = match (control.dynamics.enabled, has_response) {
            (true, false) => modifiers::SPECTRAL_DYNAMICS_HEIGHT,
            (false, true) => modifiers::RESPONSE_HEIGHT,
            (true, true) => modifiers::SPECTRAL_DYNAMICS_HEIGHT.max(modifiers::RESPONSE_HEIGHT),
            (false, false) => Layout::PANEL_H,
        };
        Some(Layout::panel_with_size(
            canvas,
            plot.x((low * high).sqrt()),
            Vec2::new(
                self.region_panel_width(index).min(canvas.width() - 24.0),
                height,
            ),
        ))
    }

    fn region_panel_width(&self, index: usize) -> f32 {
        let region = &self.params.regions[index];
        REGION_PANEL_WIDTH
            + modifiers::Modifier::REGION
                .into_iter()
                .filter(|m| m.attached_to_region(region))
                .map(|modifier| modifier.region_width(region, self.region_dynamics_compact[index]))
                .sum::<f32>()
    }

    pub(super) fn region_panel(&mut self, ui: &mut egui::Ui, canvas: Rect, rate: f32) {
        let Some(index) = self.selected_region else {
            return;
        };
        let Some(panel) = self.region_panel_rect(canvas, rate) else {
            self.clear_selection();
            return;
        };
        let width = self.region_panel_width(index);
        controls::panel_plate(&ui.painter_at(canvas), panel);
        if width <= canvas.width() - 24.0 {
            self.region_panel_contents(ui, panel, index);
            return;
        }
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(panel)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(panel));
                let area = egui::ScrollArea::horizontal()
                    .id_salt(("region-controls", index))
                    .auto_shrink([false, false])
                    .max_height(panel.height());

                theme::panel_scroll(ui, panel, area, self.theme.scrollbar, |content| {
                    let origin = content.cursor().min;
                    content.set_min_size(Vec2::new(width, panel.height() - 5.0));
                    self.region_panel_contents(
                        content,
                        Rect::from_min_size(origin, Vec2::new(width, panel.height())),
                        index,
                    );
                });
            },
        );
    }

    fn region_panel_contents(&mut self, ui: &mut egui::Ui, panel: Rect, index: usize) {
        let params = self.params.clone();
        let region = &params.regions[index];
        let base = Rect::from_min_size(panel.min, Vec2::new(REGION_PANEL_WIDTH, panel.height()));
        let target = modifiers::ModifierTarget::Region(index);
        let destination = (0..BAND_COUNT).find(|&index| !self.band_exists(index));
        let [close, listen, switch, add] = controls::panel_actions(
            ui,
            base,
            target,
            modifiers::Modifier::REGION
                .iter()
                .any(|m| !m.attached_to_region(region)),
            destination.is_some(),
        );
        if controls::delete_point_clicked(ui, &close) {
            self.delete_region(index);
            return;
        }
        if close.clicked() {
            self.clear_selection();
            return;
        }
        if controls::panel_listening(ui, &listen) {
            let target = crate::engine::audition::Target::Region(index);
            self.held_audition = Some(target);
            self.listening = Some((target, ui.input(|input| input.time)));
        }
        if switch.clicked()
            && let Some(destination) = destination
        {
            self.request_region_to_band(index, destination);
            return;
        }
        self.show_modifier_picker(&add, target);
        let mut origin = base.right_top();
        use modifiers::Modifier;
        let [first, second] = crate::region::response::order(region.reverse_responses.value());
        let modifiers = [
            Modifier::Harmonic,
            Modifier::Resonance,
            Modifier::Response(first),
            Modifier::Response(second),
            Modifier::SpectralDynamics,
        ];

        for modifier in modifiers
            .into_iter()
            .filter(|m| m.attached_to_region(region))
        {
            let module = Rect::from_min_size(
                origin,
                Vec2::new(
                    modifier.region_width(region, self.region_dynamics_compact[index]),
                    panel.height(),
                ),
            );
            origin = module.right_top();

            if self.reveal_modifier == Some((index, modifier)) {
                let clip = ui.clip_rect();

                ui.scroll_to_rect(module, Some(egui::Align::Max));

                if module.right() <= clip.right() + 0.5 {
                    self.reveal_modifier = None;
                }
            }

            modifier.show(self, ui, module, index);
        }
        ui.painter().text(
            panel.min + Vec2::new(44.0, 18.0),
            egui::Align2::LEFT_CENTER,
            format!("Spectral Region {}", index + 1),
            FontId::new(11.0, egui::FontFamily::Name(GLOBAL_FONT.into())),
            self.theme.panel.label,
        );
        let Some(gui) = &self.gui else { return };
        let setter = gui.param_setter();
        let bypass = region.bypass.value();
        if controls::panel_power(ui, base, target, !bypass, self.theme.region[index])
            .on_hover_text(if bypass {
                "Enable region"
            } else {
                "Bypass region"
            })
            .clicked()
        {
            self.set(&setter, &region.bypass, !bypass);
        }

        let edge_tip = Some("The range endpoint is at half the set gain.");
        let knobs = [
            (&region.low, "Range Start", edge_tip),
            (&region.high, "Range End", edge_tip),
            (
                &region.softness,
                "Edge Softness",
                Some("Widen the transition at each edge."),
            ),
            (&region.gain, "Gain", None),
        ];
        let accent = self.theme.region[index];

        for (slot, (param, label, tip)) in knobs.into_iter().enumerate() {
            let center = base.min + Vec2::new(47.0 + 70.0 * slot as f32, 75.0);
            let bounds = Rect::from_center_size(center, Vec2::new(70.0, 94.0));
            let builder = egui::UiBuilder::new()
                .id_salt(("region-knob", index, slot))
                .max_rect(bounds);

            ui.scope_builder(builder, |ui| {
                ui.visuals_mut().selection.bg_fill = accent.gamma_multiply(0.3);
                ui.visuals_mut().selection.stroke = Stroke::new(1.0, accent);

                let response = knob::knob(
                    ui,
                    param,
                    &setter,
                    knob::KnobAppearance {
                        center,
                        radius: 20.0,
                        grow: 1.05,
                        body_fill: 1.06,
                        label_gap: 27.0,
                        label,
                        bipolar: slot == 3,
                    },
                    knob::KnobMode::Editable,
                );

                if let Some(tip) = tip {
                    response.on_hover_text(tip);
                }
            });
        }
    }
}
