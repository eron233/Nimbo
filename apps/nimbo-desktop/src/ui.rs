//! The browser interface. Draws from state and returns what the user asked for.
use std::collections::HashMap;

use egui::{Align, Color32, CornerRadius, Frame, Key, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2};
use nimbo::address::{self, Destination, Page, SearchEngine};
use nimbo::gate::Verdict;
use nimbo::profile::{Bookmark, Profile, Theme};
use nimbo::site_data::{SiteDataSelection, NOT_CLEARED, RECREATION_WARNING};
use nimbo::tabs::{Tab, TabId, Tabs};
use nimbo::suggestions::{self, Selection};
use servo::{ContextMenuAction, ContextMenuItem, EmbedderControl, PermissionFeature, PermissionRequest, RgbColor, SelectElementOptionOrOptgroup, SimpleDialog, WebView, WebViewId};

pub enum Action {
    Go(Destination),
    OpenTab(Destination),
    Activate(TabId),
    Close(TabId),
    Pin(TabId),
    Back,
    Forward,
    Reload,
    Reopen,
    ToggleBookmark,
    RemoveBookmark(String),
    ToggleShield(String),
    SettingsChanged,
    SuspendBackground,
    ClearHistory,
    ClearSiteData(SiteDataSelection),
    #[cfg(windows)]
    ListCredentials,
    #[cfg(windows)]
    SaveCredential(String, String),
    #[cfg(windows)]
    RemoveCredential(nimbo_vault::management::CredentialKey),
    ImportBookmarks,
    ImportHistory,
    ImportBookmarksHtml,
    ExportBookmarksHtml,
    ExportHistory,
    ConfirmDownload,
    CancelDownload,
    /// Search the page again, moving by this many matches.
    Find(i32),
    CloseFind,
    /// The user answered a page control; counts as interaction with the page.
    Answered,
}

/// The search bar of the active page.
#[derive(Default)]
pub struct Find {
    pub text: String,
    /// The selected match, counted from 1, and how many there are.
    pub found: Option<(usize, usize)>,
    pub focus: bool,
}

/// Trusted chrome metadata, not an object provided by page JavaScript.
pub struct DownloadNotice {
    pub tab: TabId,
    pub source: String,
    pub suggested: String,
    pub expected: Option<u64>,
    pub saving: bool,
    pub cancelling: bool,
}

#[derive(Default)]
pub struct State {
    pub address: String,
    pub address_edited: bool,
    pub(crate) address_selection: Selection,
    /// Give the address bar the keyboard on the next pass.
    pub focus_address: bool,
    pub notice: Option<String>,
    pub clear_site_data: Option<SiteDataSelection>,
    pub download: Option<DownloadNotice>,
    pub status: Option<String>,
    pub controls: Vec<(WebViewId, EmbedderControl)>,
    pub permissions: Vec<(WebViewId, PermissionRequest)>,
    pub search: String,
    pub filter: String,
    pub file_path: String,
    pub find: Option<Find>,
    pub icons: HashMap<TabId, egui::TextureHandle>,
    /// The new tab mark and the pixel side it was drawn at.
    pub logo: Option<(usize, egui::TextureHandle)>,
    #[cfg(windows)]
    pub credentials: Option<Vec<nimbo_vault::management::CredentialKey>>,
    #[cfg(windows)]
    pub credential_site: String,
    #[cfg(windows)]
    pub credential_user: String,
}

impl State {
    /// Show the address of the active tab, discarding any edit.
    pub fn show_address(&mut self, destination: Option<&Destination>) {
        self.address = match destination {
            Some(Destination::Web(url)) => url.to_string(),
            Some(Destination::Page(Page::NewTab)) | None => String::new(),
            Some(Destination::Page(page)) => page.address().to_owned(),
        };
        self.address_edited = false;
        self.address_selection.clear();
    }
}

pub struct Model<'a> {
    pub tabs: &'a Tabs<WebView>,
    pub profile: &'a mut Profile,
    pub fullscreen: bool,
    pub verdict: Option<Verdict>,
}

pub fn address_id() -> egui::Id {
    egui::Id::unique("nimbo-address")
}

pub fn apply_theme(ctx: &egui::Context, theme: Theme, accent: [u8; 3]) {
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    });
    let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
    // The chrome is one calm surface (`strip`) around the page, which sits on it as a card;
    // `bar` is for the card, the active tab and fields. Dark follows the mark's #15171c.
    for (theme, mut visuals, strip, bar, text) in [
        (egui::Theme::Light, egui::Visuals::light(), Color32::from_rgb(232, 234, 238), Color32::from_rgb(251, 251, 252), Color32::from_gray(35)),
        (egui::Theme::Dark, egui::Visuals::dark(), Color32::from_rgb(17, 18, 22), Color32::from_rgb(30, 32, 39), Color32::from_gray(228)),
    ] {
        visuals.panel_fill = bar;
        visuals.window_fill = bar;
        visuals.faint_bg_color = strip;
        // Fields and buttons use the chrome colour: they stand out on the card and in dialogs,
        // and stay flat on the chrome itself. Fields on the chrome ask for `bar` instead.
        visuals.extreme_bg_color = strip;
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.menu_corner_radius = CornerRadius::same(10);
        visuals.window_stroke = Stroke::new(1.0, tint(bar, text, 2));
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tint(strip, text, 2));
        // User-selected accents must stay readable in both light and dark chrome.
        let accent = readable_accent(accent, text, [bar, strip]);
        visuals.selection.bg_fill = readable_selection(bar, accent, text);
        visuals.selection.stroke = Stroke::new(1.0, text);
        visuals.hyperlink_color = accent;
        visuals.widgets.noninteractive.fg_stroke.color = text;
        visuals.widgets.inactive.fg_stroke.color = text;
        for widget in [&mut visuals.widgets.noninteractive, &mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active, &mut visuals.widgets.open] {
            widget.corner_radius = CornerRadius::same(10);
        }
        visuals.widgets.inactive.weak_bg_fill = strip;
        visuals.widgets.hovered.weak_bg_fill = tint(strip, text, 2);
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        ctx.set_visuals_of(theme, visuals);
    }
}

// Relative luminance and contrast use the sRGB transfer function (WCAG 2).
// Only evaluated when applying a theme, not while painting or navigating.
fn relative_luminance(color: Color32) -> f32 {
    fn linear(channel: u8) -> f32 {
        let srgb = f32::from(channel) / 255.0;
        if srgb <= 0.04045 { srgb / 12.92 } else { ((srgb + 0.055) / 1.055).powf(2.4) }
    }
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let a = relative_luminance(a);
    let b = relative_luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn tint(from: Color32, to: Color32, step: u16) -> Color32 {
    let blend = |a: u8, b: u8| ((u16::from(a) * (16 - step) + u16::from(b) * step) / 16) as u8;
    Color32::from_rgb(blend(from.r(), to.r()), blend(from.g(), to.g()), blend(from.b(), to.b()))
}

fn readable_accent(accent: Color32, text: Color32, backgrounds: [Color32; 2]) -> Color32 {
    (0..=16)
        .map(|step| tint(accent, text, step))
        .find(|candidate| backgrounds.iter().all(|background| contrast(*candidate, *background) >= 4.5))
        .unwrap_or(text)
}

fn readable_selection(background: Color32, accent: Color32, text: Color32) -> Color32 {
    (0..=4)
        .rev()
        .map(|step| tint(background, accent, step))
        .find(|candidate| contrast(*candidate, text) >= 4.5)
        .unwrap_or(background)
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn arbitrary_accents_remain_readable_in_light_and_dark_chrome() {
        for (bar, strip, text) in [
            (Color32::WHITE, Color32::from_rgb(222, 227, 235), Color32::from_gray(35)),
            (Color32::from_rgb(41, 44, 51), Color32::from_rgb(24, 26, 31), Color32::from_gray(225)),
        ] {
            for accent in [Color32::BLACK, Color32::WHITE, Color32::RED, Color32::GREEN, Color32::BLUE] {
                let adjusted = readable_accent(accent, text, [bar, strip]);
                assert!(contrast(adjusted, bar) >= 4.5);
                assert!(contrast(adjusted, strip) >= 4.5);
                let selection = readable_selection(bar, adjusted, text);
                assert!(contrast(selection, text) >= 4.5);
                assert_ne!(selection, bar);
            }
        }
    }
}

/// Draw one pass. Returns the area left for the page, in points.
pub fn draw(ui: &mut Ui, state: &mut State, mut model: Model<'_>, actions: &mut Vec<Action>) -> Rect {
    if !model.tabs.active().is_some_and(|tab| matches!(&tab.destination, Destination::Page(Page::Settings))) {
        state.clear_site_data = None;
    }
    #[cfg(windows)]
    if model.profile.is_private() || !model.tabs.active().is_some_and(|tab| matches!(&tab.destination, Destination::Page(Page::Settings))) {
        state.credentials = None;
        state.credential_site.clear();
        state.credential_user.clear();
    }
    if !model.fullscreen {
        if model.profile.settings.vertical_tabs && ui.available_width() >= COLUMN_MIN_WINDOW {
            tab_column(ui, model.tabs, &state.icons, actions);
        } else {
            tab_strip(ui, model.tabs, &state.icons, actions);
        }
        toolbar(ui, state, &model, actions);
        if model.profile.settings.show_bookmarks_bar && !model.profile.bookmarks.is_empty() {
            bookmarks_bar(ui, &model.profile.bookmarks, actions);
        }
    }
    notices(ui, state);
    download_notice(ui, state, model.tabs, actions);
    permission(ui, state, model.tabs, actions);
    find_bar(ui, state, actions);
    let full = ui.available_rect_before_wrap();
    // The page is a card with rounded corners on the chrome; full screen gives it everything.
    let content = if model.fullscreen { full } else { page_card(full) };
    if !model.fullscreen {
        frame_page(ui, full, content);
    }
    if let Some(tab) = model.tabs.active() {
        let fill = ui.visuals().panel_fill;
        let fullscreen = model.fullscreen;
        let card = |ui: &mut Ui, draw: &mut dyn FnMut(&mut Ui)| {
            let radius = if fullscreen { CornerRadius::ZERO } else { CornerRadius::same(PAGE_RADIUS as u8) };
            ui.painter().rect_filled(content, radius, fill);
            let mut inner = content.shrink(24.0);
            let spare = (inner.width() - READING_WIDTH).max(0.0) / 2.0;
            inner = inner.shrink2(Vec2::new(spare, 0.0));
            // Lists scroll under the bottom edge of the card instead of stopping short of it.
            inner.max.y = content.max.y;
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| draw(ui));
        };
        match &tab.destination {
            Destination::Page(page) => card(ui, &mut |ui| match page {
                Page::NewTab => new_tab(ui, state, &model, actions),
                Page::History => history(ui, state, &model, actions),
                Page::Bookmarks => bookmarks(ui, &model, actions),
                Page::Settings => settings(ui, state, &mut model, actions),
            }),
            Destination::Web(url) if tab.view.is_none() => card(ui, &mut |ui| {
                unavailable(ui, tab, url.host_str().unwrap_or(url.as_str()), model.verdict, actions);
            }),
            Destination::Web(_) => {},
        }
        controls(ui, state, tab, content, actions);
    }
    if let Some(status) = state.status.as_deref().filter(|s| !s.is_empty()) {
        egui::Area::new(egui::Id::unique("status")).order(egui::Order::Tooltip).interactable(false).anchor(egui::Align2::LEFT_BOTTOM, Vec2::ZERO).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| ui.label(shorten(status, 100)));
        });
    }
    content
}

/// Space between the page card and the window edges, and its corner radius, in points.
const PAGE_MARGIN: f32 = 8.0;
const PAGE_RADIUS: f32 = 12.0;

/// Narrower windows show tabs in a row even when the side column is on: the column would
/// leave no room for the address bar.
const COLUMN_MIN_WINDOW: f32 = 640.0;
/// Widest text column of the internal pages; longer lines are hard to follow.
const READING_WIDTH: f32 = 760.0;

/// Where the page goes inside the area left by the chrome.
fn page_card(full: Rect) -> Rect {
    Rect::from_min_max(full.min + Vec2::new(PAGE_MARGIN, 0.0), full.max - Vec2::splat(PAGE_MARGIN))
}

/// Paints the chrome around the card and over its corners. The engine draws web pages
/// underneath the interface, so rounding a page means covering its corners.
fn frame_page(ui: &Ui, full: Rect, card: Rect) {
    let painter = ui.painter();
    let color = ui.visuals().faint_bg_color;
    painter.rect_filled(Rect::from_min_max(full.min, egui::pos2(card.min.x, full.max.y)), 0.0, color);
    painter.rect_filled(Rect::from_min_max(egui::pos2(card.max.x, full.min.y), full.max), 0.0, color);
    painter.rect_filled(Rect::from_min_max(egui::pos2(card.min.x, card.max.y), egui::pos2(card.max.x, full.max.y)), 0.0, color);
    for (corner, inward) in [
        (card.left_top(), Vec2::new(1.0, 1.0)),
        (card.right_top(), Vec2::new(-1.0, 1.0)),
        (card.left_bottom(), Vec2::new(1.0, -1.0)),
        (card.right_bottom(), Vec2::new(-1.0, -1.0)),
    ] {
        let points = corner_arc(corner, inward, PAGE_RADIUS);
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner, color);
        for point in &points {
            mesh.colored_vertex(*point, color);
        }
        for index in 1..points.len() as u32 {
            mesh.add_triangle(0, index, index + 1);
        }
        painter.add(egui::Shape::mesh(mesh));
        // A thin smoothed line hides the steps of the untextured triangles.
        painter.add(egui::Shape::line(points, Stroke::new(1.0, color)));
    }
}

/// The quarter circle that rounds `corner`, from the side edge to the top or bottom edge.
fn corner_arc(corner: egui::Pos2, inward: Vec2, radius: f32) -> Vec<egui::Pos2> {
    const STEPS: usize = 12;
    let center = corner + inward * radius;
    (0..=STEPS)
        .map(|step| {
            let angle = step as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
            center - Vec2::new(inward.x * radius * angle.cos(), inward.y * radius * angle.sin())
        })
        .collect()
}

#[cfg(test)]
mod card_tests {
    use super::*;

    #[test]
    fn corner_arcs_run_from_one_edge_to_the_other_and_stay_in_the_corner() {
        let corner = egui::pos2(10.0, 20.0);
        let arc = corner_arc(corner, Vec2::new(1.0, 1.0), 12.0);
        assert!((arc[0] - egui::pos2(10.0, 32.0)).length() < 1e-3);
        assert!((*arc.last().unwrap() - egui::pos2(22.0, 20.0)).length() < 1e-3);
        assert!(arc.iter().all(|p| p.x >= 10.0 - 1e-3 && p.x <= 22.0 + 1e-3 && p.y >= 20.0 - 1e-3 && p.y <= 32.0 + 1e-3));
    }

    #[test]
    fn the_card_keeps_a_margin_except_under_the_toolbar() {
        let full = Rect::from_min_max(egui::pos2(0.0, 80.0), egui::pos2(800.0, 600.0));
        let card = page_card(full);
        assert_eq!(card.min, egui::pos2(PAGE_MARGIN, 80.0));
        assert_eq!(card.max, egui::pos2(800.0 - PAGE_MARGIN, 600.0 - PAGE_MARGIN));
    }
}

fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn tab_strip(ui: &mut Ui, tabs: &Tabs<WebView>, icons: &HashMap<TabId, egui::TextureHandle>, actions: &mut Vec<Action>) {
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 2 });
    Panel::top("tabs").frame(frame).show_separator_line(false).show(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.set_min_height(32.0);
            if ui.button("+").on_hover_text("Nova aba (Ctrl+T)").clicked() {
                actions.push(Action::OpenTab(Destination::Page(Page::NewTab)));
            }
            let pinned = tabs.iter().filter(|t| t.pinned).count();
            let room = ui.available_width() - pinned as f32 * 44.0;
            let width = (room / (tabs.len() - pinned).max(1) as f32 - 2.0).clamp(72.0, 230.0);
            ScrollArea::horizontal().auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (index, tab) in tabs.iter().enumerate() {
                        tab_button(ui, tab, icons.get(&tab.id), index == tabs.active_index(), if tab.pinned { 42.0 } else { width }, false, actions);
                    }
                });
            });
        });
    });
}

/// Tabs in a column on the left, for many tabs or wide screens.
fn tab_column(ui: &mut Ui, tabs: &Tabs<WebView>, icons: &HashMap<TabId, egui::TextureHandle>, actions: &mut Vec<Action>) {
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin { left: 8, right: 4, top: 8, bottom: 8 });
    Panel::left("tabs").frame(frame).resizable(false).exact_size(228.0).show_separator_line(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if ui.add(egui::Button::new("+  Nova aba").min_size(Vec2::new(ui.available_width(), 32.0)).frame_when_inactive(false))
            .on_hover_text("Nova aba (Ctrl+T)").clicked()
        {
            actions.push(Action::OpenTab(Destination::Page(Page::NewTab)));
        }
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = ui.available_width();
            // Pinned tabs first, as in the row.
            for pinned in [true, false] {
                for (index, tab) in tabs.iter().enumerate().filter(|(_, tab)| tab.pinned == pinned) {
                    ui.scope(|ui| {
                        ui.set_width(width);
                        tab_button(ui, tab, icons.get(&tab.id), index == tabs.active_index(), width, true, actions);
                    });
                }
            }
        });
    });
}

/// Tabs narrower than this hide the close button unless active.
const CLOSE_MIN_TAB: f32 = 100.0;

/// `wide` rows (the side column) show pinned tabs with their names and a pin.
fn tab_button(ui: &mut Ui, tab: &Tab<WebView>, icon: Option<&egui::TextureHandle>, active: bool, width: f32, wide: bool, actions: &mut Vec<Action>) {
    let compact = tab.pinned && !wide;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, tab.label()));
    let visuals = ui.visuals().clone();
    let radius = CornerRadius::same(10);
    if active {
        ui.painter().rect_filled(rect, radius, visuals.panel_fill);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, radius, visuals.panel_fill.gamma_multiply(0.5));
    }
    let mark = if tab.loading {
        "⟳"
    } else if tab.playing {
        "🔊"
    } else if tab.crashed {
        "⚠"
    } else {
        ""
    };
    let initial: String = tab.label().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let icon = icon.filter(|_| mark.is_empty() && matches!(tab.destination, Destination::Web(_)));
    let pin = if tab.pinned && wide { "📌 " } else { "" };
    let text = match (compact, mark) {
        (true, "") if icon.is_some() => String::new(),
        (true, "") => initial,
        (true, mark) => mark.to_owned(),
        (false, _) => format!("{pin}{}", tab.label()),
    };
    let color = if tab.is_suspended() && !active { visuals.weak_text_color() } else { visuals.text_color() };
    // With many tabs, only the active one keeps its button, so the others can show what they are.
    let closable = !tab.pinned && (active || width >= CLOSE_MIN_TAB);
    let close_width = if closable { 26.0 } else { 0.0 };
    let mut inner = rect.shrink2(Vec2::new(10.0, 4.0));
    inner.max.x -= close_width - 6.0_f32.min(close_width);
    if let Some(icon) = icon {
        let center = if compact { rect.center() } else { inner.left_center() + Vec2::new(8.0, 0.0) };
        egui::Image::new((icon.id(), Vec2::splat(16.0))).paint_at(ui, Rect::from_center_size(center, Vec2::splat(16.0)));
        inner.min.x += 22.0;
    } else if !compact && !mark.is_empty() {
        // The mark takes the place of the icon, so the title does not move.
        ui.painter().text(inner.left_center() + Vec2::new(8.0, 0.0), egui::Align2::CENTER_CENTER, mark, egui::TextStyle::Body.resolve(ui.style()), color);
        inner.min.x += 22.0;
    }
    // Too little room left for even a few letters: the icon alone says more than an ellipsis.
    let crowded = !compact && inner.min.x > rect.min.x + 22.0 && inner.width() < 24.0;
    let text = if crowded { String::new() } else { text };
    let layout = if compact { Layout::centered_and_justified(egui::Direction::LeftToRight) } else { Layout::left_to_right(Align::Center) };
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(layout), |ui| {
        ui.add(egui::Label::new(RichText::new(text).color(color)).truncate().selectable(false));
    });
    let mut closed = false;
    if closable {
        let area = Rect::from_center_size(rect.right_center() - Vec2::new(15.0, 0.0), Vec2::splat(20.0));
        let close = ui.put(area, egui::Button::new(RichText::new("×").size(15.0)).frame(active || response.hovered()).frame_when_inactive(false));
        closed = close.on_hover_text("Fechar (Ctrl+W)").clicked();
    }
    if closed || response.middle_clicked() {
        actions.push(Action::Close(tab.id));
    } else if response.clicked() {
        actions.push(Action::Activate(tab.id));
    }
    let state = if tab.is_suspended() {
        "\n(suspensa para poupar memória)"
    } else if tab.loading {
        "\n(carregando)"
    } else if tab.playing {
        "\n(reproduzindo som)"
    } else if tab.crashed {
        "\n(parou de funcionar)"
    } else {
        ""
    };
    let response = response.on_hover_text(format!("{}\n{}{state}", tab.label(), shorten(tab.destination.address(), 90)));
    response.context_menu(|ui| {
        if ui.button(if tab.pinned { "Desafixar aba" } else { "Fixar aba" }).clicked() {
            actions.push(Action::Pin(tab.id));
        }
        if ui.button("Duplicar aba").clicked() {
            actions.push(Action::Activate(tab.id));
            actions.push(Action::OpenTab(tab.destination.clone()));
        }
        if ui.button("Reabrir aba fechada").clicked() {
            actions.push(Action::Reopen);
        }
        ui.separator();
        if ui.button("Fechar aba").clicked() {
            actions.push(Action::Close(tab.id));
        }
    });
}

fn toolbar(ui: &mut Ui, state: &mut State, model: &Model<'_>, actions: &mut Vec<Action>) {
    let Some(tab) = model.tabs.active() else { return };
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin::symmetric(8, 6));
    Panel::top("toolbar").frame(frame).show_separator_line(false).show(ui, |ui| {
        ui.horizontal(|ui| {
            let view = tab.view.as_ref();
            for (icon, hint, enabled, action) in [
                ("⏴", "Voltar (Alt+←)", view.is_some_and(|v| v.can_go_back()), Action::Back),
                ("⏵", "Avançar (Alt+→)", view.is_some_and(|v| v.can_go_forward()), Action::Forward),
                ("⟳", "Recarregar (Ctrl+R)", matches!(tab.destination, Destination::Web(_)), Action::Reload),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(icon).min_size(Vec2::splat(28.0)).frame_when_inactive(false)).on_hover_text(hint).clicked() {
                    actions.push(action);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                menu(ui, model, actions);
                shield_button(ui, tab, model, actions);
                bookmark_button(ui, tab, model, actions);
                address_bar(ui, state, tab, model, actions);
            });
        });
    });
}

fn address_bar(ui: &mut Ui, state: &mut State, tab: &Tab<WebView>, model: &Model<'_>, actions: &mut Vec<Action>) {
    let secure = match &tab.destination {
        Destination::Web(url) if url.scheme() == "https" => "🔒",
        Destination::Web(url) if url.scheme() == "http" => "⚠",
        _ => "🔍",
    };
    let hint = format!("Pesquise no {} ou digite um endereço", model.profile.settings.search.name());
    // Consume plain arrow navigation before TextEdit can move its cursor.
    // No results means the editor keeps its normal keyboard behavior.
    if state.address_edited && ui.memory(|m| m.has_focus(address_id()))
        && ui.input(|i| i.modifiers == egui::Modifiers::NONE && (i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)))
    {
        let entries = address_suggestions(&state.address, model.profile);
        if !entries.is_empty() {
            for (key, forward) in [(Key::ArrowDown, true), (Key::ArrowUp, false)] {
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    state.address_selection.step(&entries, forward);
                }
            }
        }
    }
    let response = ui.add(
        TextEdit::singleline(&mut state.address)
            .id(address_id())
            .hint_text(hint)
            .prefix(secure)
            .background_color(ui.visuals().panel_fill)
            .margin(Margin::symmetric(12, 6))
            .desired_width(f32::INFINITY),
    );
    if state.focus_address {
        response.request_focus();
        state.focus_address = false;
    }
    if response.gained_focus()
        && let Some(mut edit) = egui::TextEdit::load_state(ui.ctx(), response.id)
    {
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(state.address.chars().count()));
        edit.cursor.set_char_range(Some(all));
        edit.store(ui.ctx(), response.id);
    }
    if response.changed() {
        state.address_edited = true;
        state.address_selection.clear();
    }
    if response.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            let entries = address_suggestions(&state.address, model.profile);
            let chosen = state.address_selection.selected(&entries).and_then(Destination::parse);
            if let Some(destination) = chosen.or_else(|| address::resolve(&state.address, model.profile.settings.search)) {
                actions.push(Action::Go(destination));
            }
        } else if ui.input(|i| i.key_pressed(Key::Escape)) {
            state.show_address(Some(&tab.destination));
        }
        state.address_selection.clear();
    }
    if response.has_focus() && state.address_edited {
        let entries = address_suggestions(&state.address, model.profile);
        suggestions_popup(ui, &response, &entries, state.address_selection.selected(&entries), actions);
    }
}

fn address_suggestions<'a>(query: &str, profile: &'a Profile) -> Vec<suggestions::Entry<'a>> {
    let bookmarks = profile.bookmarks.iter().map(|b| (b.title.as_str(), b.address.as_str()));
    let visits = profile.history.iter().rev().map(|v| (v.title.as_str(), v.address.as_str()));
    suggestions::find(query, bookmarks.chain(visits))
}

fn suggestions_popup(ui: &mut Ui, anchor: &egui::Response, found: &[suggestions::Entry<'_>], selected: Option<&str>, actions: &mut Vec<Action>) {
    if found.is_empty() { return; }
    egui::Area::new(egui::Id::unique("suggestions")).order(egui::Order::Foreground).fixed_pos(anchor.rect.left_bottom() + Vec2::new(0.0, 4.0)).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(anchor.rect.width() - 16.0);
            for &(title, address) in found {
                let text = format!("{}  —  {}", shorten(title, 60), shorten(address, 80));
                // React on press: the click itself would first take focus from the address bar.
                if ui.selectable_label(selected == Some(address), text).is_pointer_button_down_on()
                    && let Some(destination) = Destination::parse(address)
                {
                    actions.push(Action::Go(destination));
                }
            }
        });
    });
}

fn bookmark_button(ui: &mut Ui, tab: &Tab<WebView>, model: &Model<'_>, actions: &mut Vec<Action>) {
    let marked = model.profile.is_bookmarked(tab.destination.address());
    let button = egui::Button::new(if marked { "★" } else { "☆" }).min_size(Vec2::splat(28.0)).frame_when_inactive(false);
    let enabled = matches!(tab.destination, Destination::Web(_));
    if ui.add_enabled(enabled, button).on_hover_text("Favorito (Ctrl+D)").clicked() {
        actions.push(Action::ToggleBookmark);
    }
}

fn shield_button(ui: &mut Ui, tab: &Tab<WebView>, model: &Model<'_>, actions: &mut Vec<Action>) {
    let settings = &model.profile.settings;
    let host = match &tab.destination {
        Destination::Web(url) => url.host_str(),
        Destination::Page(_) => None,
    };
    let active = settings.block_ads && host.is_some_and(|h| !settings.shield_exceptions.contains(h));
    let label = if active && tab.blocked > 0 { format!("🛡 {}", tab.blocked) } else { "🛡".to_owned() };
    let color = if active { ui.visuals().hyperlink_color } else { ui.visuals().weak_text_color() };
    ui.menu_button(RichText::new(label).color(color), |ui| {
        ui.set_min_width(220.0);
        match host {
            Some(host) if settings.block_ads => {
                ui.strong(host);
                ui.label(format!("{} anúncios e rastreadores bloqueados", tab.blocked));
                if ui.button(if active { "Desativar neste site" } else { "Ativar neste site" }).clicked() {
                    actions.push(Action::ToggleShield(host.to_owned()));
                }
            },
            Some(_) => {
                ui.label("O bloqueador está desligado nas configurações.");
            },
            None => {
                ui.label("Nada a bloquear nesta página.");
            },
        }
    });
}

fn menu(ui: &mut Ui, model: &Model<'_>, actions: &mut Vec<Action>) {
    ui.menu_button("☰", |ui| {
        ui.set_min_width(230.0);
        if model.profile.is_private() {
            ui.weak("Janela privada");
            ui.separator();
        }
        if ui.add(egui::Button::new("Nova aba").shortcut_text("Ctrl+T")).clicked() {
            actions.push(Action::OpenTab(Destination::Page(Page::NewTab)));
        }
        if ui.add(egui::Button::new("Reabrir aba fechada").shortcut_text("Ctrl+Shift+T")).clicked() {
            actions.push(Action::Reopen);
        }
        ui.separator();
        if ui.button("Suspender abas em segundo plano").on_hover_text(
            "Libera as abas ociosas; preserva abas fixadas, com mídia, edição, navegação ou operação pendente. As páginas suspensas serão recarregadas."
        ).clicked() {
            actions.push(Action::SuspendBackground);
        }
        for (page, shortcut) in [(Page::History, "Ctrl+H"), (Page::Bookmarks, "Ctrl+Shift+O"), (Page::Settings, "")] {
            if ui.add(egui::Button::new(page.title()).shortcut_text(shortcut)).clicked() {
                actions.push(Action::OpenTab(Destination::Page(page)));
            }
        }
    });
}

fn bookmarks_bar(ui: &mut Ui, bookmarks: &[Bookmark], actions: &mut Vec<Action>) {
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 6 });
    Panel::top("bookmarks").frame(frame).show_separator_line(false).show(ui, |ui| {
        ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                for bookmark in bookmarks {
                    bookmark_link(ui, bookmark, 24, actions);
                }
            });
        });
    });
}

fn bookmark_link(ui: &mut Ui, bookmark: &Bookmark, max: usize, actions: &mut Vec<Action>) {
    let name = if bookmark.title.is_empty() { &bookmark.address } else { &bookmark.title };
    let response = ui.add(egui::Button::new(shorten(name, max)).frame_when_inactive(false));
    bookmark_actions(response, bookmark, actions);
}

/// What clicking a bookmark does, wherever it is shown.
fn bookmark_actions(response: egui::Response, bookmark: &Bookmark, actions: &mut Vec<Action>) {
    let response = response.on_hover_text(&bookmark.address);
    let Some(destination) = Destination::parse(&bookmark.address) else { return };
    if response.middle_clicked() {
        actions.push(Action::OpenTab(destination));
    } else if response.clicked() {
        actions.push(Action::Go(destination));
    }
    response.context_menu(|ui| {
        if ui.button("Remover favorito").clicked() {
            actions.push(Action::RemoveBookmark(bookmark.address.clone()));
        }
    });
}

const TILE: Vec2 = Vec2::new(104.0, 84.0);
const TILE_GAP: f32 = 8.0;

/// How many tiles fit in a row of this width, and how many rows in this height (at most two).
fn tile_grid(space: Vec2) -> (usize, usize) {
    let fit = |space: f32, tile: f32| ((space + TILE_GAP) / (tile + TILE_GAP)).floor().max(0.0) as usize;
    (fit(space.x, TILE.x).max(1), fit(space.y, TILE.y).min(2))
}

/// Bookmarks of the new tab page, as centred rows of tiles. Shows only what fits.
fn bookmark_tiles(ui: &mut Ui, bookmarks: &[Bookmark], actions: &mut Vec<Action>) {
    let (columns, rows) = tile_grid(ui.available_size());
    for row in bookmarks.chunks(columns).take(rows) {
        let used = row.len() as f32 * (TILE.x + TILE_GAP) - TILE_GAP;
        let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TILE.y), Sense::hover());
        let mut corner = egui::pos2(area.center().x - used / 2.0, area.min.y);
        for bookmark in row {
            bookmark_tile(ui, Rect::from_min_size(corner, TILE), bookmark, actions);
            corner.x += TILE.x + TILE_GAP;
        }
        ui.add_space(TILE_GAP);
    }
}

fn bookmark_tile(ui: &mut Ui, rect: Rect, bookmark: &Bookmark, actions: &mut Vec<Action>) {
    let name = if bookmark.title.is_empty() { &bookmark.address } else { &bookmark.title };
    let response = ui.allocate_rect(rect, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let visuals = ui.visuals();
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(10), visuals.faint_bg_color);
    }
    let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let badge = Rect::from_center_size(rect.center_top() + Vec2::new(0.0, 32.0), Vec2::splat(40.0));
    ui.painter().rect_filled(badge, CornerRadius::same(12), visuals.selection.bg_fill);
    ui.painter().text(badge.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(18.0), visuals.selection.stroke.color);
    let label = Rect::from_min_max(egui::pos2(rect.min.x + 6.0, badge.max.y + 4.0), rect.max - Vec2::new(6.0, 4.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(label).layout(Layout::centered_and_justified(egui::Direction::LeftToRight)), |ui| {
        ui.add(egui::Label::new(RichText::new(name).size(12.0)).truncate().selectable(false));
    });
    bookmark_actions(response, bookmark, actions);
}

#[cfg(test)]
mod tile_tests {
    use super::*;

    #[test]
    fn tiles_fill_the_width_and_never_overflow_the_height() {
        assert_eq!(tile_grid(Vec2::new(560.0, 400.0)), (5, 2));
        assert_eq!(tile_grid(Vec2::new(560.0, 100.0)), (5, 1));
        assert_eq!(tile_grid(Vec2::new(560.0, 50.0)), (5, 0));
        // Always at least one column, even when the window is narrower than a tile.
        assert_eq!(tile_grid(Vec2::new(40.0, 200.0)), (1, 2));
    }
}

fn notices(ui: &mut Ui, state: &mut State) {
    let Some(text) = state.notice.clone() else { return };
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin::symmetric(12, 6));
    Panel::top("notice").frame(frame).show_separator_line(false).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Fechar").clicked() {
                    state.notice = None;
                }
                // A browser result (including a long suspension count or
                // privacy report) must remain readable at the window width.
                // Wrapping rather than ellipsizing also preserves its text
                // for accessibility inspection.
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(text).wrap()));
            });
        });
    });
}

fn download_notice(ui: &mut Ui, state: &State, tabs: &Tabs<WebView>, actions: &mut Vec<Action>) {
    let Some(download) = &state.download else { return };
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin::symmetric(12, 8));
    Panel::top("download-consent").frame(frame).show_separator_line(false).show(ui, |ui| {
        ui.strong(match (download.saving, nimbo::gate::isolated()) {
            (true, true) => "Download em andamento",
            (false, true) => "Oferta de download",
            (true, false) => "Download em andamento (laboratório local)",
            (false, false) => "Oferta de download (laboratório local)",
        });
        let tab = tabs.iter().find(|tab| tab.id == download.tab);
        let tab_name = tab.map_or("Aba fechada".into(), |tab| shorten(tab.label(), 48));
        ui.label(format!("Aba: {tab_name} · arquivo sugerido: {}", download.suggested));
        // Source may be long. Scrollable text keeps the complete URL visible
        // without allowing server text to consume the entire window.
        egui::ScrollArea::vertical().id_salt("download-source").max_height(48.0).show(ui, |ui| {
            ui.label(format!("Origem: {}", download.source));
        });
        ui.horizontal_wrapped(|ui| {
            if download.cancelling {
                ui.label("Cancelando…");
                return;
            }
            if download.saving {
                if ui.button("Cancelar download").clicked() {
                    actions.push(Action::CancelDownload);
                }
                return;
            }
            ui.label(match download.expected {
                Some(bytes) => format!("{bytes} bytes · oferta expira em até 25 s"),
                None => "Tamanho desconhecido · limite de 128 MiB · oferta expira em até 25 s".into(),
            });
            if tabs.active().map(|tab| tab.id) == Some(download.tab) {
                if ui.button("Escolher destino…").clicked() {
                    actions.push(Action::ConfirmDownload);
                }
            } else if ui.button("Ir para aba de origem").clicked() {
                actions.push(Action::Activate(download.tab));
            }
            if ui.button("Recusar").clicked() {
                actions.push(Action::CancelDownload);
            }
        });
    });
}

fn find_bar(ui: &mut Ui, state: &mut State, actions: &mut Vec<Action>) {
    let Some(find) = &mut state.find else { return };
    let frame = Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin::symmetric(12, 6));
    Panel::top("find").frame(frame).show_separator_line(false).show(ui, |ui| {
        ui.horizontal(|ui| {
            let fill = ui.visuals().panel_fill;
            let field = ui.add(TextEdit::singleline(&mut find.text).hint_text("Buscar na página").background_color(fill).margin(Margin::symmetric(10, 5)).desired_width(260.0));
            if std::mem::take(&mut find.focus) {
                field.request_focus();
            }
            let (enter, shift) = ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift));
            if field.changed() {
                actions.push(Action::Find(0));
            } else if field.lost_focus() && enter {
                actions.push(Action::Find(if shift { -1 } else { 1 }));
                find.focus = true;
            }
            for (label, hint, step) in [("⏶", "Anterior (Shift+F3)", -1), ("⏷", "Próxima (F3)", 1)] {
                if ui.add_enabled(!find.text.is_empty(), egui::Button::new(label)).on_hover_text(hint).clicked() {
                    actions.push(Action::Find(step));
                }
            }
            match find.found {
                Some((_, 0)) if !find.text.is_empty() => {
                    ui.weak("Nada encontrado");
                },
                Some((current, total)) if !find.text.is_empty() => {
                    ui.weak(format!("{current} de {total}"));
                },
                _ => {},
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Fechar").on_hover_text("Esc").clicked() {
                    actions.push(Action::CloseFind);
                }
            });
        });
    });
}

/// Site icon reduced to what a tab shows, whatever size the site sent. `None` if malformed.
pub fn tab_icon(image: &servo::Image) -> Option<egui::ColorImage> {
    const SIDE: usize = 32;
    let (width, height) = (image.width as usize, image.height as usize);
    let (bytes, blue_first) = match image.format {
        servo::PixelFormat::RGBA8 => (4, false),
        servo::PixelFormat::BGRA8 => (4, true),
        servo::PixelFormat::RGB8 => (3, false),
        _ => return None,
    };
    let data = image.data();
    if width == 0 || height == 0 || data.len() < width.checked_mul(height)?.checked_mul(bytes)? {
        return None;
    }
    let (columns, rows) = (width.min(SIDE), height.min(SIDE));
    let mut pixels = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        for column in 0..columns {
            // Average of the source pixels under this one, weighted by opacity.
            let (mut sum, mut count) = ([0u64; 4], 0);
            for y in row * height / rows..(row + 1) * height / rows {
                for x in column * width / columns..(column + 1) * width / columns {
                    let at = (y * width + x) * bytes;
                    let alpha = if bytes == 4 { u64::from(data[at + 3]) } else { 255 };
                    for channel in 0..3 {
                        sum[channel] += u64::from(data[at + channel]) * alpha;
                    }
                    sum[3] += alpha;
                    count += 1;
                }
            }
            let opacity = sum[3].max(1);
            let [mut red, green, mut blue] = [sum[0], sum[1], sum[2]].map(|c| (c / opacity) as u8);
            if blue_first {
                std::mem::swap(&mut red, &mut blue);
            }
            pixels.push(Color32::from_rgba_unmultiplied(red, green, blue, (sum[3] / count) as u8));
        }
    }
    Some(egui::ColorImage::new([columns, rows], pixels))
}

fn permission(ui: &mut Ui, state: &mut State, tabs: &Tabs<WebView>, actions: &mut Vec<Action>) {
    let Some(tab) = tabs.active() else { return };
    let Some(view) = tab.view.as_ref().map(|v| v.id()) else { return };
    let Some(index) = state.permissions.iter().position(|(id, _)| *id == view) else { return };
    let what = match state.permissions[index].1.feature() {
        PermissionFeature::Geolocation => "saber sua localização",
        PermissionFeature::Notifications | PermissionFeature::Push => "enviar notificações",
        PermissionFeature::Camera => "usar a câmera",
        PermissionFeature::Microphone => "usar o microfone",
        PermissionFeature::Midi => "usar dispositivos MIDI",
        PermissionFeature::Bluetooth => "usar o Bluetooth",
        PermissionFeature::PersistentStorage => "guardar dados permanentemente",
        PermissionFeature::ScreenWakeLock(_) => "manter a tela ligada",
        _ => "usar um recurso do dispositivo",
    };
    let mut answer = None;
    Panel::top("permission").frame(Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(Margin::symmetric(12, 8))).show_separator_line(false).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(format!("{} quer {what}.", tab.destination.address().split('/').nth(2).unwrap_or("Esta página")));
            if ui.button("Permitir").clicked() {
                answer = Some(true);
            }
            if ui.button("Negar").clicked() {
                answer = Some(false);
            }
        });
    });
    if let Some(allow) = answer {
        let (_, request) = state.permissions.remove(index);
        if allow { request.allow() } else { request.deny() }
        actions.push(Action::Answered);
    }
}

fn unavailable(ui: &mut Ui, tab: &Tab<WebView>, host: &str, verdict: Option<Verdict>, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.25);
        ui.set_max_width(560.0);
        if tab.crashed {
            ui.heading("Esta página parou de funcionar");
            ui.label("As outras abas não foram afetadas.");
            ui.add_space(12.0);
            if ui.button("Recarregar").clicked() {
                actions.push(Action::Reload);
            }
            return;
        }
        match verdict {
            Some(Verdict::Locked) => {
                ui.heading("Sites externos ainda estão bloqueados");
                ui.add_space(8.0);
                ui.label(format!("{host} não foi aberto e nenhum dado foi enviado."));
                ui.label("Esta versão de testes só abre páginas deste computador. A internet será liberada quando o isolamento de segurança das páginas for validado no Windows.");
            },
            Some(Verdict::Forbidden) => {
                ui.heading("O Nimbo não abre este tipo de endereço");
            },
            _ => {
                ui.spinner();
            },
        }
    });
}

fn new_tab(ui: &mut Ui, state: &mut State, model: &Model<'_>, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.14);
        logo(ui, state, 72.0);
        ui.add_space(10.0);
        ui.label(RichText::new("Nimbo").size(40.0).strong());
        ui.weak(if model.profile.is_private() { "Janela privada: nada fica salvo ao fechar." } else { "Seu navegador. Seus recursos. Seus dados." });
        ui.add_space(22.0);
        let width = 560.0_f32.min(ui.available_width());
        let search = ui.add(
            TextEdit::singleline(&mut state.search)
                .hint_text(format!("Pesquise no {} ou digite um endereço", model.profile.settings.search.name()))
                .prefix("🔍")
                .margin(Margin::symmetric(16, 11))
                .desired_width(width),
        );
        if search.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && let Some(destination) = address::resolve(&state.search, model.profile.settings.search)
        {
            state.search.clear();
            actions.push(Action::Go(destination));
        }
        ui.add_space(22.0);
        ui.set_max_width(width);
        bookmark_tiles(ui, &model.profile.bookmarks, actions);
    });
}

/// The Nimbo mark, redrawn only when the display scale changes.
fn logo(ui: &mut Ui, state: &mut State, side: f32) {
    let pixels = nimbo::logo::clamp_side((side * ui.pixels_per_point()).round() as usize);
    if state.logo.as_ref().is_none_or(|(drawn, _)| *drawn != pixels) {
        let (drawn, rgba) = nimbo::logo::rgba(pixels);
        let colors = rgba.chunks_exact(4).map(|c| Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3])).collect();
        let texture = ui.ctx().load_texture("nimbo-logo", egui::ColorImage::new([drawn, drawn], colors), egui::TextureOptions::LINEAR);
        state.logo = Some((drawn, texture));
    }
    if let Some((_, texture)) = &state.logo {
        ui.add(egui::Image::new((texture.id(), Vec2::splat(side))));
    }
}

fn history(ui: &mut Ui, state: &mut State, model: &Model<'_>, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.heading("Histórico");
        ui.add(TextEdit::singleline(&mut state.filter).hint_text("Buscar no histórico"));
        if ui.button("Limpar histórico").clicked() {
            actions.push(Action::ClearHistory);
        }
    });
    ui.separator();
    let filter = state.filter.to_lowercase();
    let visits: Vec<_> = model
        .profile
        .history
        .iter()
        .rev()
        .filter(|v| filter.is_empty() || v.title.to_lowercase().contains(&filter) || v.address.to_lowercase().contains(&filter))
        .collect();
    if visits.is_empty() {
        ui.weak("Nada por aqui.");
    }
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, 22.0, visits.len(), |ui, rows| {
        for visit in &visits[rows] {
            ui.horizontal(|ui| {
                let name = if visit.title.is_empty() { &visit.address } else { &visit.title };
                if ui.link(shorten(name, 80)).clicked()
                    && let Some(destination) = Destination::parse(&visit.address)
                {
                    actions.push(Action::Go(destination));
                }
                ui.add(egui::Label::new(RichText::new(&visit.address).weak()).truncate());
            });
        }
    });
}

fn bookmarks(ui: &mut Ui, model: &Model<'_>, actions: &mut Vec<Action>) {
    ui.heading("Favoritos");
    ui.separator();
    if model.profile.bookmarks.is_empty() {
        ui.weak("Use a estrela ou Ctrl+D para guardar uma página aqui.");
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for bookmark in &model.profile.bookmarks {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Remover").clicked() {
                        actions.push(Action::RemoveBookmark(bookmark.address.clone()));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        bookmark_link(ui, bookmark, 60, actions);
                        ui.add(egui::Label::new(RichText::new(&bookmark.address).weak()).truncate());
                    });
                });
            });
        }
    });
}

/// Title of a group of settings.
fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(15.0).strong());
    ui.add_space(4.0);
}

fn settings(ui: &mut Ui, _state: &mut State, model: &mut Model<'_>, actions: &mut Vec<Action>) {
    let private = model.profile.is_private();
    #[cfg(windows)]
    let credentials_available = !private;
    let before = model.profile.settings.clone();
    let settings = &mut model.profile.settings;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.heading("Configurações");
        ui.add_space(20.0);
        section(ui, "Aparência");
        ui.horizontal(|ui| {
            for (theme, name) in [(Theme::System, "Sistema"), (Theme::Light, "Claro"), (Theme::Dark, "Escuro")] {
                ui.selectable_value(&mut settings.theme, theme, name);
            }
            ui.label("Cor:");
            ui.color_edit_button_srgb(&mut settings.accent);
        });
        ui.checkbox(&mut settings.show_bookmarks_bar, "Mostrar barra de favoritos");
        ui.checkbox(&mut settings.vertical_tabs, "Abas na lateral");
        ui.add_space(20.0);
        section(ui, "Importação e exportação");
        ui.add_enabled_ui(!private, |ui| {
            if ui.button("Importar favoritos do Chrome e do Edge").clicked() {
                actions.push(Action::ImportBookmarks);
            }
            if ui.button("Importar favoritos de um arquivo HTML").clicked() {
                actions.push(Action::ImportBookmarksHtml);
            }
            if ui.button("Importar histórico do Chrome (JSON)").clicked() {
                actions.push(Action::ImportHistory);
            }
            if ui.button("Exportar favoritos (HTML)").clicked() {
                actions.push(Action::ExportBookmarksHtml);
            }
            if ui.button("Exportar histórico (JSON)").clicked() {
                actions.push(Action::ExportHistory);
            }
        });
        if private {
            ui.weak("Importação e exportação ficam indisponíveis na janela privada.");
        } else {
            ui.weak("Escolha um arquivo exportado; o Nimbo não lê senhas, cookies ou bancos de histórico de outros navegadores.");
        }
        ui.add_space(20.0);
        section(ui, "Pesquisa");
        ui.horizontal(|ui| {
            for engine in SearchEngine::ALL {
                ui.selectable_value(&mut settings.search, engine, engine.name());
            }
        });
        ui.add_space(20.0);
        section(ui, "Privacidade");
        ui.checkbox(&mut settings.block_ads, "Bloquear anúncios e rastreadores");
        let mut removed = None;
        for host in &settings.shield_exceptions {
            ui.horizontal(|ui| {
                ui.label(format!("Desativado em {host}"));
                if ui.button("Reativar").clicked() {
                    removed = Some(host.clone());
                }
            });
        }
        if let Some(host) = removed {
            settings.shield_exceptions.remove(&host);
        }
        ui.horizontal(|ui| {
            if ui.button("Limpar histórico").clicked() {
                actions.push(Action::ClearHistory);
            }
            if ui.button("Limpar dados de sites…").clicked() {
                _state.clear_site_data = Some(SiteDataSelection::all());
            }
        });
        ui.weak("O Nimbo não envia telemetria. Histórico, favoritos e ajustes ficam só neste computador.");
        ui.add_space(20.0);
        #[cfg(windows)]
        if credentials_available {
            credential_settings(ui, _state, actions);
            ui.add_space(20.0);
        }
        section(ui, "Desempenho");
        ui.horizontal(|ui| {
            ui.label("Suspender abas paradas após (minutos, 0 desliga):");
            ui.add(egui::DragValue::new(&mut settings.suspend_after_minutes).range(0..=240));
        });
        ui.checkbox(&mut settings.restore_session, "Reabrir as abas da última sessão");
    });
    clear_site_data_dialog(ui, _state, private, actions);
    if *settings != before {
        actions.push(Action::SettingsChanged);
    }
}

fn clear_site_data_dialog(ui: &Ui, state: &mut State, private: bool, actions: &mut Vec<Action>) {
    let Some(mut selected) = state.clear_site_data.take() else { return; };
    let mut dismissed = false;
    egui::Modal::new(egui::Id::unique("clear-site-data")).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        ui.heading("Limpar dados de sites");
        ui.label(if private {
            "Somente os dados desta sessão privada do Nimbo."
        } else {
            "Todos os sites deste perfil do Nimbo, somente nas categorias escolhidas."
        });
        ui.checkbox(&mut selected.cookies, "Cookies (pode desconectar contas)");
        ui.checkbox(&mut selected.local_storage, "Armazenamento local (localStorage)");
        ui.checkbox(&mut selected.session_storage, "Armazenamento de sessão (sessionStorage)");
        ui.checkbox(&mut selected.http_cache, "Cache HTTP");
        ui.separator();
        ui.weak(NOT_CLEARED);
        ui.weak(RECREATION_WARNING);
        ui.horizontal(|ui| {
            let cancel = ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            let confirm = ui.add_enabled(selected.any(), egui::Button::new("Confirmar limpeza")).clicked();
            if cancel {
                dismissed = true;
            } else if confirm {
                actions.push(Action::ClearSiteData(selected));
                dismissed = true;
            }
        });
    });
    if !dismissed {
        state.clear_site_data = Some(selected);
    }
}

#[cfg(windows)]
fn credential_settings(ui: &mut Ui, state: &mut State, actions: &mut Vec<Action>) {
    section(ui, "Cofre de credenciais locais");
    ui.weak("Protegido pelo usuário Windows deste perfil. Não realiza login automático, não preenche sites e não importa senhas de outros navegadores.");
    if state.credentials.is_none() {
        if ui.button("Abrir gerenciamento local").clicked() {
            actions.push(Action::ListCredentials);
        }
        return;
    }
    ui.horizontal(|ui| {
        if ui.button("Atualizar lista").clicked() { actions.push(Action::ListCredentials); }
        if ui.button("Fechar gerenciamento").clicked() {
            state.credentials = None;
            state.credential_site.clear();
            state.credential_user.clear();
        }
    });
    let Some(keys) = &state.credentials else { return };
    if keys.is_empty() { ui.weak("Nenhuma credencial guardada."); }
    for key in keys {
        ui.horizontal_wrapped(|ui| {
            ui.label(key.origin());
            ui.label(key.display_username());
            ui.label("••••••••"); // fixed mask, not the password length
            if ui.button("Substituir").clicked() {
                actions.push(Action::SaveCredential(key.origin().to_owned(), key.username().to_owned()));
            }
            if ui.button("Excluir").clicked() {
                actions.push(Action::RemoveCredential(key.clone()));
            }
        });
    }
    ui.separator();
    ui.label("Site HTTPS (somente origem; sem caminho, consulta ou fragmento)");
    ui.add(TextEdit::singleline(&mut state.credential_site).char_limit(512).hint_text("https://exemplo.com"));
    ui.label("Usuário");
    ui.add(TextEdit::singleline(&mut state.credential_user).char_limit(255));
    if ui.add_enabled(!state.credential_site.is_empty() && !state.credential_user.is_empty(),
        egui::Button::new("Guardar ou substituir senha…")).clicked() {
        actions.push(Action::SaveCredential(
            std::mem::take(&mut state.credential_site), std::mem::take(&mut state.credential_user)));
    }
}

/// Form controls, dialogs and menus requested by the active page.
fn controls(ui: &mut Ui, state: &mut State, tab: &Tab<WebView>, content: Rect, actions: &mut Vec<Action>) {
    let Some(view) = tab.view.as_ref().map(|v| v.id()) else { return };
    let scale = ui.ctx().pixels_per_point();
    let place = |rect: servo::DeviceIntRect| content.min + Vec2::new(rect.min.x as f32, rect.max.y as f32) / scale;
    for (id, control) in std::mem::take(&mut state.controls) {
        if id != view {
            state.controls.push((id, control));
            continue;
        }
        let kept = match control {
            EmbedderControl::SimpleDialog(dialog) => simple_dialog(ui, tab.label(), dialog).map(EmbedderControl::SimpleDialog),
            EmbedderControl::ContextMenu(menu) => {
                let mut chosen = None;
                let outside = popup(ui, "context-menu", place(menu.position()), |ui| {
                    for item in menu.items() {
                        match item {
                            ContextMenuItem::Item { label, action, enabled } => {
                                if ui.add_enabled(*enabled, egui::Button::new(context_label(*action).unwrap_or(label)).frame_when_inactive(false)).clicked() {
                                    chosen = Some(*action);
                                }
                            },
                            ContextMenuItem::Separator => {
                                ui.separator();
                            },
                        }
                    }
                });
                match chosen {
                    Some(action) => {
                        actions.push(Action::Answered);
                        menu.select(action);
                        None
                    },
                    None if outside => {
                        menu.dismiss();
                        None
                    },
                    None => Some(EmbedderControl::ContextMenu(menu)),
                }
            },
            EmbedderControl::SelectElement(mut select) => {
                let mut selected = select.selected_options();
                let multiple = select.allow_select_multiple();
                let mut done = false;
                let outside = popup(ui, "select", place(select.position()), |ui| {
                    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        let mut option = |ui: &mut Ui, o: &servo::SelectElementOption| {
                            let on = selected.contains(&o.id);
                            if ui.add_enabled(!o.is_disabled, egui::Button::selectable(on, &o.label)).clicked() {
                                if !multiple {
                                    selected = vec![o.id];
                                    done = true;
                                } else if on {
                                    selected.retain(|id| *id != o.id);
                                } else {
                                    selected.push(o.id);
                                }
                            }
                        };
                        for entry in select.options() {
                            match entry {
                                SelectElementOptionOrOptgroup::Option(o) => option(ui, o),
                                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                    ui.weak(label);
                                    options.iter().for_each(|o| option(ui, o));
                                },
                            }
                        }
                    });
                });
                select.select(selected);
                if done || outside {
                    actions.push(Action::Answered);
                    select.submit();
                    None
                } else {
                    Some(EmbedderControl::SelectElement(select))
                }
            },
            EmbedderControl::ColorPicker(mut picker) => {
                let current = picker.current_color().map_or([0; 3], |c| [c.red, c.green, c.blue]);
                let mut color = current;
                let mut done = false;
                let outside = popup(ui, "color", place(picker.position()), |ui| {
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut color);
                        done = ui.button("OK").clicked();
                    });
                });
                picker.select(Some(RgbColor { red: color[0], green: color[1], blue: color[2] }));
                // The color panel opens outside this popup, so only close on an unchanged color.
                if done || (outside && color == current && !egui::Popup::is_any_open(ui.ctx())) {
                    picker.submit();
                    None
                } else {
                    Some(EmbedderControl::ColorPicker(picker))
                }
            },
            EmbedderControl::FilePicker(picker) => file_picker(ui, &mut state.file_path, picker).map(EmbedderControl::FilePicker),
            EmbedderControl::Tooltip(tooltip) => {
                egui::Area::new(egui::Id::unique("page-tooltip")).order(egui::Order::Tooltip).interactable(false).fixed_pos(ui.ctx().pointer_hover_pos().unwrap_or(content.min) + Vec2::splat(14.0)).show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| ui.label(shorten(&tooltip.text, 300)));
                });
                Some(EmbedderControl::Tooltip(tooltip))
            },
            EmbedderControl::InputMethod(input) => Some(EmbedderControl::InputMethod(input)),
        };
        if let Some(control) = kept {
            state.controls.push((id, control));
        }
    }
}

/// Returns whether the user clicked elsewhere or pressed Escape.
fn popup(ui: &Ui, name: &str, position: egui::Pos2, contents: impl FnOnce(&mut Ui)) -> bool {
    let id = egui::Id::unique(name);
    let (pass, now) = (ui.ctx().cumulative_pass_nr(), ui.input(|i| i.time));
    // Time at which the popup appeared; a gap in passes means that it is a new one.
    let opened = ui.ctx().data_mut(|d| {
        let opened = match d.get_temp::<(u64, f64)>(id) {
            Some((last, opened)) if pass <= last + 1 => opened,
            _ => now,
        };
        d.insert_temp(id, (pass, opened));
        opened
    });
    let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(position).constrain(true).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(140.0);
            contents(ui);
        });
    });
    // Presses, not clicks: releasing the button that opened the popup must not close it.
    ui.input(|i| {
        let new_press = i.pointer.any_pressed() && i.time > opened;
        i.key_pressed(Key::Escape) || new_press && !area.response.contains_pointer()
    })
}

fn simple_dialog(ui: &Ui, origin: &str, dialog: SimpleDialog) -> Option<SimpleDialog> {
    let mut dialog = dialog;
    let mut answer = None;
    egui::Modal::new(egui::Id::unique("page-dialog")).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.strong(shorten(origin, 60));
        ui.add_space(6.0);
        let message = match &dialog {
            SimpleDialog::Alert(d) => d.message(),
            SimpleDialog::Confirm(d) => d.message(),
            SimpleDialog::Prompt(d) => d.message(),
        };
        ScrollArea::vertical().max_height(260.0).show(ui, |ui| ui.label(shorten(message, 4000)));
        if let SimpleDialog::Prompt(prompt) = &mut dialog {
            let mut value = prompt.current_value().to_owned();
            let field = ui.text_edit_singleline(&mut value);
            if ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            if field.changed() {
                prompt.set_current_value(&value);
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                answer = Some(true);
            }
            if !matches!(dialog, SimpleDialog::Alert(_)) && ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(false);
            }
        });
    });
    match (answer, dialog) {
        (None, dialog) => return Some(dialog),
        (Some(_), SimpleDialog::Alert(d)) => d.confirm(),
        (Some(true), SimpleDialog::Confirm(d)) => d.confirm(),
        (Some(false), SimpleDialog::Confirm(d)) => d.dismiss(),
        (Some(true), SimpleDialog::Prompt(d)) => d.confirm(),
        (Some(false), SimpleDialog::Prompt(d)) => d.dismiss(),
    }
    None
}

/// Typed path rather than a native dialog, to avoid another dependency for now.
fn file_picker(ui: &Ui, path: &mut String, mut picker: servo::FilePicker) -> Option<servo::FilePicker> {
    let mut answer = None;
    egui::Modal::new(egui::Id::unique("file-picker")).show(ui.ctx(), |ui| {
        ui.set_width(460.0);
        ui.strong(if picker.select_directory() { "Enviar pasta" } else { "Enviar arquivo" });
        ui.label("Cole o caminho completo. A página só recebe o que você escolher.");
        ui.add(TextEdit::singleline(path).desired_width(f32::INFINITY));
        let chosen = std::path::PathBuf::from(path.trim().trim_matches('"'));
        let valid = if picker.select_directory() { chosen.is_dir() } else { chosen.is_file() };
        ui.horizontal(|ui| {
            if ui.add_enabled(valid, egui::Button::new("Enviar")).clicked() {
                answer = Some(Some(chosen));
            }
            if ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(None);
            }
        });
    });
    match answer {
        None => return Some(picker),
        Some(Some(chosen)) => {
            picker.select(&[chosen]);
            picker.submit();
        },
        Some(None) => picker.dismiss(),
    }
    path.clear();
    None
}

fn context_label(action: ContextMenuAction) -> Option<&'static str> {
    Some(match action {
        ContextMenuAction::GoBack => "Voltar",
        ContextMenuAction::GoForward => "Avançar",
        ContextMenuAction::Reload => "Recarregar",
        ContextMenuAction::CopyLink => "Copiar endereço do link",
        ContextMenuAction::OpenLinkInNewWebView => "Abrir link em nova aba",
        ContextMenuAction::CopyImageLink => "Copiar endereço da imagem",
        ContextMenuAction::OpenImageInNewView => "Abrir imagem em nova aba",
        ContextMenuAction::Cut => "Recortar",
        ContextMenuAction::Copy => "Copiar",
        ContextMenuAction::Paste => "Colar",
        ContextMenuAction::SelectAll => "Selecionar tudo",
    })
}
