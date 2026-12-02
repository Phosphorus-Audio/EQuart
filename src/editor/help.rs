use super::*;

const FRAME_HELP: &str = "equart-context-help";
const IDLE_HINT: &str = "Hover over a control for help.";

#[derive(Clone, Copy)]
struct Hint {
    title: &'static str,
    text: &'static str,
}

#[derive(Clone, Copy, Default)]
struct FrameHelp {
    enabled: bool,
    hint: Option<Hint>,
}

pub(super) fn begin(ui: &egui::Ui, enabled: bool) {
    ui.data_mut(|data| {
        data.insert_temp(
            egui::Id::unique(FRAME_HELP),
            FrameHelp {
                enabled,
                hint: None,
            },
        )
    });
}

pub(super) fn hint(response: &Response, title: &'static str, text: &'static str) {
    if response.hovered() {
        set_hint(response, title, text);
    }
}

pub(super) fn tooltip(response: Response, title: &'static str, text: &'static str) -> Response {
    if set_hint(&response, title, text) {
        response
    } else {
        response.on_hover_text(text)
    }
}

fn set_hint(response: &Response, title: &'static str, text: &'static str) -> bool {
    response.ctx.data_mut(|data| {
        let help = data.get_temp_mut_or_default::<FrameHelp>(egui::Id::unique(FRAME_HELP));
        if help.enabled && response.hovered() {
            help.hint = Some(Hint { title, text });
        }
        help.enabled
    })
}

impl EquartEditor {
    pub(super) fn draw_help(&mut self, ui: &mut egui::Ui, canvas: Rect) {
        let layout = self.display_preferences.read().layout;
        let outer = Layout::plot_outer(canvas, layout.meter_visible);
        let center = Pos2::new(outer.right() - 15.0, canvas.top() + 17.0);
        let rect = Rect::from_center_size(center, Vec2::splat(24.0));
        let button = ui
            .interact(
                rect,
                ui.make_persistent_id("context-help-toggle"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let mut enabled = layout.help_enabled;

        if button.clicked() {
            self.save_display_preferences(ui.ctx(), |prefs| {
                prefs.layout.help_enabled = !enabled;
            });
            enabled = self.display_preferences.read().layout.help_enabled;
        }

        let label = if enabled {
            "Hide contextual help"
        } else {
            "Show contextual help"
        };
        button.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, enabled, label));

        let painter = ui.painter_at(canvas);
        let text = self.theme.text;
        let ink = if button.hovered() || button.has_focus() {
            text.primary
        } else if enabled {
            self.theme.panel.accent
        } else {
            text.muted
        };
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            "?",
            FontId::proportional(17.0),
            ink,
        );

        if !enabled {
            button.on_hover_text(label);
            return;
        }

        hint(
            &button,
            "Contextual help",
            "Click the question mark to hide help.",
        );
        let current = ui
            .data(|data| data.get_temp::<FrameHelp>(egui::Id::unique(FRAME_HELP)))
            .and_then(|help| help.hint);
        let plot = spectrum::Plot::new(outer, self.telemetry.sample_rate());
        let heading = spectrum::spectrum_heading(&painter, self.spectrum_range(), text.muted);
        let right = plot.rect.right() - heading.size().x - 12.0;
        let top = canvas.top() + 8.0;

        let Some(current) = current else {
            painter.text(
                Pos2::new(right, center.y),
                egui::Align2::RIGHT_CENTER,
                IDLE_HINT,
                FontId::proportional(11.0),
                text.muted,
            );
            return;
        };

        let width = (canvas.width() * 0.38).min(280.0);
        let title = painter.layout_no_wrap(
            current.title.into(),
            FontId::proportional(11.0),
            text.heading,
        );
        let body = painter.layout(
            current.text.into(),
            FontId::proportional(11.0),
            text.primary,
            width,
        );
        let left = right - title.size().x.max(body.size().x) - 16.0;
        let title_pos = Pos2::new(left + 8.0, top + 5.0);
        let body_pos = title_pos + Vec2::new(0.0, title.size().y + 3.0);
        let plate = Rect::from_min_max(
            Pos2::new(left, top),
            Pos2::new(right, body_pos.y + body.size().y + 5.0),
        );
        painter.rect_filled(plate, 5.0, theme::with_alpha(self.theme.panel.menu, 234));
        painter.galley(title_pos, title, text.heading);
        painter.galley(body_pos, body, text.primary);
    }
}
