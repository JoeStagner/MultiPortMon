#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::collections::HashMap;
use std::time::Duration;

use eframe::egui;
use multiportmon::{CheckResult, Endpoint, Monitor};
use serde::{Deserialize, Serialize};

const CONFIG_KEY: &str = "monitor_config";

fn diagnostic_timestamp<T: chrono::TimeZone>(time: &chrono::DateTime<T>) -> String
where
    T::Offset: std::fmt::Display,
{
    format!("[{}]", time.format("%H:%M:%S"))
}

fn wrap_status_card(ui: &mut egui::Ui, width: f32, left: f32, right: f32) {
    if ui.cursor().left() + width > right && ui.cursor().left() > left {
        ui.end_row();
    }
}

fn interval_input(ui: &mut egui::Ui, seconds: &mut u64) -> egui::Response {
    let id = ui.make_persistent_id("interval_input");
    let mut text = ui
        .data_mut(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| seconds.to_string());
    let response = ui.add_sized(
        [48.0, ui.spacing().interact_size.y],
        egui::TextEdit::singleline(&mut text).id(id),
    );
    if response.changed() {
        if let Ok(value) = text.parse() {
            *seconds = value;
        }
    }
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, text));
    } else {
        ui.data_mut(|data| data.remove::<String>(id));
    }
    response
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct EndpointEntry {
    address: String,
    enabled: bool,
}

#[derive(Serialize, Deserialize)]
struct Config {
    endpoints: Vec<EndpointEntry>,
    interval_seconds: u64,
    #[serde(default)]
    endpoints_height: Option<f32>,
    #[serde(default)]
    diagnostics_height: Option<f32>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            endpoints: Vec::new(),
            interval_seconds: 10,
            endpoints_height: None,
            diagnostics_height: None,
        }
    }
}

impl Config {
    fn selected_addresses(&self) -> Vec<String> {
        self.endpoints
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| entry.address.trim())
            .filter(|address| !address.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

struct MonitorApp {
    config: Config,
    monitor: Option<Monitor>,
    active_endpoints: Vec<String>,
    statuses: HashMap<String, CheckResult>,
    diagnostics: Vec<CheckResult>,
    error: Option<String>,
}

impl Default for MonitorApp {
    fn default() -> Self {
        Self {
            config: Config::default(),
            monitor: None,
            active_endpoints: Vec::new(),
            statuses: HashMap::new(),
            diagnostics: Vec::new(),
            error: None,
        }
    }
}

impl MonitorApp {
    fn show_diagnostics(&self, ctx: &egui::Context) -> egui::Rect {
        let height = (ctx.screen_rect().height() * 0.25).clamp(75.0, 180.0);
        egui::TopBottomPanel::bottom("diagnostics_panel")
            .resizable(true)
            .default_height(self.config.diagnostics_height.unwrap_or(height))
            .min_height(75.0)
            .max_height((ctx.screen_rect().height() - 150.0).max(75.0))
            .show(ctx, |ui| {
                ui.heading("Diagnostics");
                self.show_diagnostics_list(ui);
            })
            .response
            .rect
    }

    fn show_diagnostics_list(&self, ui: &mut egui::Ui) -> egui::scroll_area::ScrollAreaOutput<()> {
        egui::ScrollArea::vertical()
            .id_salt("diagnostics_list")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .max_height(ui.available_height())
            .show(ui, |ui| {
                if self.diagnostics.is_empty() {
                    ui.weak("No diagnostic results yet.");
                }
                for result in self.diagnostics.iter().rev() {
                    let color = if result.success {
                        egui::Color32::LIGHT_GREEN
                    } else {
                        egui::Color32::LIGHT_RED
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(diagnostic_timestamp(&result.completed_at));
                        ui.colored_label(color, if result.success { "OK" } else { "Failed" });
                        ui.strong(&result.address);
                        ui.label(&result.detail);
                    });
                }
            })
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        cc.egui_ctx.set_style(style);
        let mut app = Self::default();
        app.config = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, CONFIG_KEY))
            .unwrap_or_default();
        app
    }

    fn start(&mut self) {
        let addresses = self.config.selected_addresses();
        if addresses.is_empty() {
            self.error = Some("Enable at least one non-empty endpoint.".to_owned());
            return;
        }
        if self.config.interval_seconds == 0 {
            self.error = Some("Interval must be at least one second.".to_owned());
            return;
        }

        let endpoints = addresses
            .iter()
            .map(|address| Endpoint {
                address: address.clone(),
            })
            .collect();
        let mut monitor = Monitor::new(endpoints, self.config.interval_seconds);
        monitor.start();
        self.active_endpoints = addresses;
        self.statuses.clear();
        self.diagnostics.clear();
        self.error = None;
        self.monitor = Some(monitor);
    }

    fn stop(&mut self) {
        if let Some(mut monitor) = self.monitor.take() {
            monitor.stop();
        }
    }

    fn poll(&mut self) {
        if let Some(monitor) = &mut self.monitor {
            let results = monitor.poll();
            for result in results {
                self.record_result(result);
            }
        }
    }

    fn record_result(&mut self, result: CheckResult) {
        if result.diagnostic {
            self.diagnostics.push(result.clone());
            if self.diagnostics.len() > 300 {
                self.diagnostics.remove(0);
            }
        }
        self.statuses.insert(result.address.clone(), result);
    }
}

impl MonitorApp {
    fn show_endpoints(&mut self, ctx: &egui::Context, diagnostics_top: f32) -> egui::Rect {
        let endpoint_height = (120.0 + self.config.endpoints.len().div_ceil(2) as f32 * 38.0)
            .min(ctx.screen_rect().height() * 0.45);
        egui::TopBottomPanel::top("endpoints_panel")
            .resizable(true)
            .default_height(self.config.endpoints_height.unwrap_or(endpoint_height))
            .min_height(100.0)
            .max_height((diagnostics_top - 150.0).max(100.0))
            .frame(egui::Frame::group(&ctx.style()).inner_margin(16.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("endpoint_section")
                    .auto_shrink([false, false])
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.heading("Endpoints");
                            ui.weak(if self.monitor.is_some() {
                                "Stop monitoring to edit endpoints."
                            } else {
                                "Select the endpoints you want to monitor."
                            });
                        });
                        ui.add_space(6.0);
                        ui.add_enabled_ui(self.monitor.is_none(), |ui| {
                            let mut remove = None;
                            let spacing = ui.spacing().item_spacing.x;
                            let checkbox_width = ui.spacing().interact_size.y;
                            let remove_width = ui.fonts(|fonts| {
                                fonts
                                    .layout_no_wrap(
                                        "Remove".to_owned(),
                                        egui::TextStyle::Button.resolve(ui.style()),
                                        egui::Color32::WHITE,
                                    )
                                    .size()
                                    .x
                            }) + 2.0 * ui.spacing().button_padding.x;
                            let column_width = (ui.available_width() - spacing) / 2.0;
                            let width =
                                (column_width - checkbox_width - remove_width - 2.0 * spacing)
                                    .max(40.0);
                            for (row, entries) in self.config.endpoints.chunks_mut(2).enumerate() {
                                ui.columns(2, |columns| {
                                    for (column, entry) in entries.iter_mut().enumerate() {
                                        columns[column].horizontal(|ui| {
                                            ui.checkbox(&mut entry.enabled, "");
                                            ui.scope(|ui| {
                                                let visuals = ui.visuals_mut();
                                                visuals.widgets.inactive.bg_stroke =
                                                    egui::Stroke::new(
                                                        1.0_f32,
                                                        egui::Color32::from_gray(110),
                                                    );
                                                ui.add_sized(
                                                    [width, ui.spacing().interact_size.y],
                                                    egui::TextEdit::singleline(&mut entry.address)
                                                        .background_color(egui::Color32::from_gray(
                                                            48,
                                                        ))
                                                        .hint_text(
                                                            "host:port or https://example.com",
                                                        ),
                                                );
                                            });
                                            if ui.button("Remove").clicked() {
                                                remove = Some(row * 2 + column);
                                            }
                                        });
                                    }
                                });
                            }
                            if let Some(index) = remove {
                                self.config.endpoints.remove(index);
                            }
                            if ui.button("+ Add endpoint").clicked() {
                                self.config.endpoints.push(EndpointEntry {
                                    address: String::new(),
                                    enabled: true,
                                });
                            }
                        });
                    });
            })
            .response
            .rect
    }
}

impl eframe::App for MonitorApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, CONFIG_KEY, &self.config);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.monitor.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        let diagnostics = self.show_diagnostics(ctx);
        let endpoints = self.show_endpoints(ctx, diagnostics.top());
        self.config.diagnostics_height = Some(diagnostics.height());
        self.config.endpoints_height = Some(endpoints.height());
        let diagnostics_top = diagnostics.top();
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled_ui(self.monitor.is_none(), |ui| {
                            ui.label("Interval (seconds)");
                            interval_input(ui, &mut self.config.interval_seconds);
                        });
                        if ui
                            .add_enabled(
                                self.monitor.is_none(),
                                egui::Button::new("Start monitoring"),
                            )
                            .clicked()
                        {
                            self.start();
                        }
                        if ui
                            .add_enabled(self.monitor.is_some(), egui::Button::new("Stop"))
                            .clicked()
                        {
                            self.stop();
                        }
                        if let Some(monitor) = &self.monitor {
                            match monitor.seconds_until_next_check() {
                                Some(seconds) => {
                                    ui.label(format!("Next check in {seconds}s"));
                                }
                                None => {
                                    ui.label("Starting checks...");
                                }
                            }
                        }
                    });
                    if let Some(error) = &self.error {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }

                    ui.add_space(12.0);
                    ui.heading("Status");
                    let status_height = (diagnostics_top - ui.cursor().top() - 8.0).max(50.0);
                    egui::ScrollArea::vertical()
                        .id_salt("status_list")
                        .auto_shrink([false, false])
                        .max_height(status_height)
                        .show(ui, |ui| {
                            if self.active_endpoints.is_empty() {
                                ui.weak("Start monitoring to see endpoint status.");
                            } else {
                                let available_width = ui.available_width();
                                let left = ui.cursor().left();
                                let right = left + available_width;
                                ui.horizontal_wrapped(|ui| {
                                    for address in &self.active_endpoints {
                                        let result = self.statuses.get(address);
                                        let (color, state) = match result {
                                            Some(result) if result.success => {
                                                (egui::Color32::from_rgb(29, 100, 65), "UP")
                                            }
                                            Some(_) => {
                                                (egui::Color32::from_rgb(130, 42, 48), "DOWN")
                                            }
                                            None => (egui::Color32::from_gray(65), "PENDING"),
                                        };
                                        let font = egui::TextStyle::Body.resolve(ui.style());
                                        let text_width = ui.fonts(|fonts| {
                                            [
                                                state,
                                                address.as_str(),
                                                result.map_or("", |r| r.detail.as_str()),
                                            ]
                                            .into_iter()
                                            .map(|text| {
                                                fonts
                                                    .layout_no_wrap(
                                                        text.to_owned(),
                                                        font.clone(),
                                                        egui::Color32::WHITE,
                                                    )
                                                    .size()
                                                    .x
                                            })
                                            .fold(0.0_f32, f32::max)
                                        });
                                        let card_width =
                                            (text_width + 24.0).min(available_width).max(24.0);
                                        wrap_status_card(ui, card_width, left, right);
                                        egui::Frame::new()
                                            .fill(color)
                                            .corner_radius(6.0)
                                            .inner_margin(12.0)
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    ui.set_width((card_width - 24.0).max(1.0));
                                                    ui.set_max_width((card_width - 24.0).max(1.0));
                                                    ui.strong(state);
                                                    ui.label(
                                                        egui::RichText::new(address)
                                                            .color(egui::Color32::WHITE),
                                                    );
                                                    if let Some(result) = result {
                                                        ui.label(
                                                            egui::RichText::new(&result.detail)
                                                                .color(egui::Color32::WHITE),
                                                        );
                                                    }
                                                });
                                            });
                                    }
                                });
                            }
                        });
                });
        });
    }
}

impl Drop for MonitorApp {
    fn drop(&mut self) {
        self.stop();
    }
}

mod icon;

fn network_icon() -> egui::IconData {
    egui::IconData {
        rgba: icon::network_icon_rgba(),
        width: 32,
        height: 32,
    }
}

fn main() -> eframe::Result {
    eframe::run_native(
        "MultiPortMon",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("MultiPortMon: TCP endpoint monitoring")
                .with_icon(network_icon())
                .with_inner_size([1200.0, 900.0])
                .with_min_inner_size([360.0, 300.0]),
            persist_window: true,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(MonitorApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::Storage;

    #[test]
    fn diagnostic_timestamp_has_padded_local_time() {
        use chrono::TimeZone;
        let time = chrono::FixedOffset::east_opt(3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 1, 3, 4, 5)
            .unwrap();
        assert_eq!(diagnostic_timestamp(&time), "[03:04:05]");
    }

    #[test]
    fn diagnostics_keep_latest_300_newest_first() {
        let mut app = MonitorApp::default();
        for i in 0..305 {
            app.record_result(CheckResult {
                address: i.to_string(),
                success: true,
                detail: String::new(),
                diagnostic: true,
                completed_at: chrono::Local::now(),
            });
        }
        assert_eq!(app.diagnostics.len(), 300);
        let displayed: Vec<_> = app
            .diagnostics
            .iter()
            .rev()
            .map(|r| r.address.as_str())
            .collect();
        assert_eq!(displayed.first(), Some(&"304"));
        assert_eq!(displayed.last(), Some(&"5"));
    }

    #[test]
    fn interval_input_width_is_fixed() {
        let ctx = egui::Context::default();
        for mut seconds in [1, 123456, u64::MAX] {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = interval_input(ui, &mut seconds);
                    assert!(response.rect.width() <= 60.0);
                });
            });
        }
    }

    #[test]
    fn diagnostics_scroll_with_mouse_wheel() {
        let ctx = egui::Context::default();
        let mut app = MonitorApp::default();
        app.diagnostics = (0..100)
            .map(|i| CheckResult {
                address: format!("example{i}.com:443"),
                success: false,
                detail: "Connection failed".into(),
                diagnostic: true,
                completed_at: chrono::Local::now(),
            })
            .collect();
        let mut offset = 0.0;
        for scroll in [false, true, false] {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500.0, 200.0),
                )),
                ..Default::default()
            };
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(100.0, 100.0)));
            if scroll {
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -100.0),
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let output = app.show_diagnostics_list(ui);
                    assert!(output.content_size.y > output.inner_rect.height());
                    offset = output.state.offset.y;
                });
            });
        }
        assert!(offset > 0.0, "diagnostics did not scroll");
    }

    #[test]
    fn endpoints_boundary_can_be_dragged() {
        let ctx = egui::Context::default();
        let mut app = MonitorApp::default();
        let mut bottom = 0.0;
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let diagnostics_top = app.show_diagnostics(ctx).top();
                bottom = app.show_endpoints(ctx, diagnostics_top).bottom();
            });
            bottom
        };
        let original = run(vec![]);
        let start = egui::pos2(400.0, original);
        run(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let moved = run(vec![egui::Event::PointerMoved(
            start + egui::vec2(0.0, 60.0),
        )]);
        assert!(
            moved > original + 30.0,
            "boundary did not move: {original} -> {moved}"
        );
    }

    #[test]
    fn diagnostics_boundary_can_be_dragged() {
        let ctx = egui::Context::default();
        let app = MonitorApp::default();
        let mut top = 0.0;
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                top = app.show_diagnostics(ctx).top();
            });
            top
        };
        let original = run(vec![]);
        let start = egui::pos2(400.0, original);
        run(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let moved = run(vec![egui::Event::PointerMoved(
            start + egui::vec2(0.0, -60.0),
        )]);
        assert!(
            moved < original - 30.0,
            "boundary did not move: {original} -> {moved}"
        );
    }

    #[test]
    fn diagnostics_remain_visible_when_resized_and_full() {
        let ctx = egui::Context::default();
        let mut app = MonitorApp::default();
        app.diagnostics = (0..100)
            .map(|i| CheckResult {
                address: format!("example{i}.com:443"),
                success: false,
                detail: "Connection failed".into(),
                diagnostic: true,
                completed_at: chrono::Local::now(),
            })
            .collect();
        for (width, height) in [(1200.0, 900.0), (360.0, 300.0), (700.0, 500.0)] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, height),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let diagnostics = app.show_diagnostics(ctx);
                let central = egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for _ in 0..100 {
                            ui.label("Status card");
                        }
                    });
                });
                assert!(
                    diagnostics.top() >= 0.0 && diagnostics.bottom() <= height,
                    "height={height}, diagnostics={diagnostics:?}"
                );
                assert!(diagnostics.height() >= 75.0);
                assert!(central.response.rect.bottom() <= diagnostics.top());
            });
        }
    }

    #[test]
    fn status_cards_wrap_and_reflow_with_available_width() {
        let ctx = egui::Context::default();
        for (width, expected_rows) in [(350.0, 2), (650.0, 1), (250.0, 3)] {
            let mut cards = Vec::new();
            let mut area = egui::Rect::NOTHING;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 400.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let available = ui.available_width();
                    let left = ui.cursor().left();
                    area = ui
                        .horizontal_wrapped(|ui| {
                            for _ in 0..3 {
                                wrap_status_card(ui, 150.0, left, left + available);
                                let response = egui::Frame::new()
                                    .inner_margin(12.0)
                                    .show(ui, |ui| {
                                        ui.set_width(126.0);
                                        ui.label("Status");
                                    })
                                    .response;
                                cards.push(response.rect);
                            }
                        })
                        .response
                        .rect;
                    assert!(
                        cards
                            .iter()
                            .all(|rect| rect.right() <= area.left() + available + 0.1),
                        "width={width}, available={available}, area={area:?}, cards={cards:?}"
                    );
                });
            });
            let rows = cards
                .iter()
                .map(|rect| rect.top().round() as i32)
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(rows.len(), expected_rows);
            assert!(area.bottom() >= cards.last().unwrap().bottom());
        }
    }

    #[derive(Default)]
    struct MemoryStorage(HashMap<String, String>);

    impl eframe::Storage for MemoryStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn configuration_round_trips_and_selects_only_enabled_endpoints() {
        let config = Config {
            endpoints: vec![
                EndpointEntry {
                    address: " localhost:80 ".into(),
                    enabled: true,
                },
                EndpointEntry {
                    address: "example.com:443".into(),
                    enabled: false,
                },
                EndpointEntry {
                    address: " ".into(),
                    enabled: true,
                },
            ],
            interval_seconds: 42,
            endpoints_height: Some(260.0),
            diagnostics_height: Some(180.0),
        };
        let mut storage = MemoryStorage::default();
        eframe::set_value(&mut storage, CONFIG_KEY, &config);
        let restored: Config = eframe::get_value(&storage, CONFIG_KEY).unwrap();
        assert_eq!(restored.endpoints[0].address, " localhost:80 ");
        assert!(!restored.endpoints[1].enabled);
        assert_eq!(restored.interval_seconds, 42);
        assert_eq!(restored.endpoints_height, Some(260.0));
        assert_eq!(restored.diagnostics_height, Some(180.0));
        assert_eq!(restored.selected_addresses(), ["localhost:80"]);
    }

    #[test]
    fn saved_section_sizes_restore_in_new_context() {
        let mut app = MonitorApp::default();
        app.config.endpoints_height = Some(260.0);
        app.config.diagnostics_height = Some(180.0);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            let diagnostics = app.show_diagnostics(ctx);
            let endpoints = app.show_endpoints(ctx, diagnostics.top());
            assert!((diagnostics.height() - 180.0).abs() < 1.0);
            assert!((endpoints.height() - 260.0).abs() < 1.0);
        });
    }

    #[test]
    fn old_configuration_loads_without_section_sizes() {
        let mut storage = MemoryStorage::default();
        storage.set_string(CONFIG_KEY, "(endpoints:[],interval_seconds:10)".to_owned());
        let restored: Config = eframe::get_value(&storage, CONFIG_KEY).unwrap();
        assert!(restored.endpoints_height.is_none());
        assert!(restored.diagnostics_height.is_none());
    }

    #[test]
    fn start_requires_a_selected_nonempty_endpoint() {
        let mut app = MonitorApp::default();
        app.config.endpoints.push(EndpointEntry {
            address: "example.com:80".into(),
            enabled: false,
        });
        app.start();
        assert!(app.monitor.is_none());
        assert!(app.error.is_some());
    }
}
