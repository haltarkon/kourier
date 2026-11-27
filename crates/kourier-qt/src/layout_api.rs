//! `App.layout` (L3b): the `LayoutController` QObject that QML's groups, tabs and dividers read
//! and call. Every invokable is one `Layout` operation whose effects the App carries out through
//! the same path as the two-pane invokables (the source's slot API), then the models are
//! refreshed and the layout saved once.
//!
//! `openConversation`, the restore and these invokables all drive ONE `Layout`; a group keeps
//! its slot (its pane models in the pool) for its whole life.

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;

use cxx::UniquePtr;
use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use kourier_model::ConversationId;
use kourier_viewmodel::layout::{
    self, At, Edge, Edge4, Effects, GroupId, Layout, Mins, Order, PaneOp, Rect, SideView, TabId,
    TabKind, View,
};

use crate::app::pinned;
use crate::bridge::qobject::{self, App, DividerListModel, GroupListModel, TabListModel};
use crate::models;

/// Marks a model or controller as owned by C++ for QML's collector: a `QObject*` that an
/// invokable hands to QML without a parent would otherwise get JavaScript ownership and be
/// deleted by the collector while Rust still owns it.
pub fn keep_ownership<T>(ptr: *mut T) {
    // SAFETY: the pointer is null or a live QObject made by cxx-qt (every type passed here has
    // QObject as its first base).
    unsafe { qobject::keep_ownership(ptr.cast()) };
}

/// The grid's room before QML says (`setArea`).
const DEFAULT_AREA: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1200.0,
    h: 800.0,
};
/// The smallest group before QML says.
const DEFAULT_MINS: Mins = Mins {
    group_w: 320.0,
    group_h: 240.0,
};

/// Rust side of `LayoutController`.
pub struct LayoutRust {
    /// The App (set once by it; one Qt thread).
    pub(crate) app: *mut App,
    pub(crate) groups: *mut GroupListModel,
    pub(crate) dividers: *mut DividerListModel,
    owned_groups: UniquePtr<GroupListModel>,
    owned_dividers: UniquePtr<DividerListModel>,
    /// Every tab of every group in reading order (the narrow form's one row).
    pub(crate) all_tabs: *mut TabListModel,
    owned_all_tabs: UniquePtr<TabListModel>,
    tabs: BTreeMap<GroupId, UniquePtr<TabListModel>>,
    last: Option<View>,
    area: Rect,
    mins: Mins,
    generation: u64,
    pub(crate) group_count: i32,
    pub(crate) across: i32,
    pub(crate) focused_group: i32,
    pub(crate) settings_shown: bool,
    pub(crate) has_settings: bool,
    pub(crate) details_shown: bool,
    pub(crate) has_details: bool,
    pub(crate) details_group: i32,
    pub(crate) details_kind: QString,
    pub(crate) details_origin: i64,
    pub(crate) details_before: i64,
    pub(crate) details_conv: i64,
    pub(crate) details_account: i64,
    pub(crate) details_user: QString,
    pub(crate) viewer_shown: bool,
    pub(crate) has_viewer: bool,
    pub(crate) viewer_group: i32,
    pub(crate) search_shown: bool,
    pub(crate) has_search: bool,
    pub(crate) search_group: i32,
    pub(crate) chat_ids: QString,
    pub(crate) side_view: QString,
    pub(crate) side_shown: bool,
    pub(crate) side_width: f64,
    pub(crate) side_at: QString,
}

impl Default for LayoutRust {
    fn default() -> Self {
        Self {
            app: std::ptr::null_mut(),
            groups: std::ptr::null_mut(),
            dividers: std::ptr::null_mut(),
            owned_groups: UniquePtr::null(),
            owned_dividers: UniquePtr::null(),
            all_tabs: std::ptr::null_mut(),
            owned_all_tabs: UniquePtr::null(),
            tabs: BTreeMap::new(),
            last: None,
            area: DEFAULT_AREA,
            mins: DEFAULT_MINS,
            generation: 0,
            group_count: 0,
            across: 1,
            focused_group: 0,
            settings_shown: false,
            has_settings: false,
            details_shown: false,
            has_details: false,
            details_group: 0,
            details_kind: QString::default(),
            details_origin: 0,
            details_before: 0,
            details_conv: 0,
            details_account: 0,
            details_user: QString::default(),
            viewer_shown: false,
            has_viewer: false,
            viewer_group: 0,
            search_shown: false,
            has_search: false,
            search_group: 0,
            chat_ids: QString::default(),
            side_view: QString::from("chats"),
            side_shown: true,
            side_width: 0.0,
            side_at: QString::from("left"),
        }
    }
}

impl LayoutRust {
    /// Makes the two fixed models and remembers the App.
    pub(crate) fn setup(&mut self, app: *mut App) {
        self.app = app;
        self.owned_groups = qobject::new_group_list_model();
        self.owned_dividers = qobject::new_divider_list_model();
        self.groups = self.owned_groups.as_mut_ptr();
        self.dividers = self.owned_dividers.as_mut_ptr();
        keep_ownership(self.groups);
        keep_ownership(self.dividers);
        self.owned_all_tabs = qobject::new_tab_list_model();
        self.all_tabs = self.owned_all_tabs.as_mut_ptr();
        keep_ownership(self.all_tabs);
    }

    /// The room and the smallest group the rows are built for.
    pub(crate) fn geometry(&self) -> (Rect, Mins) {
        (self.area, self.mins)
    }
}

fn edge_of(text: &str) -> Option<Edge4> {
    match text {
        "left" => Some(Edge4::Left),
        "right" => Some(Edge4::Right),
        "top" => Some(Edge4::Top),
        "bottom" => Some(Edge4::Bottom),
        _ => None,
    }
}

fn side_view_of(text: &str) -> Option<SideView> {
    match text {
        "chats" => Some(SideView::Chats),
        "archive" => Some(SideView::Archive),
        "search" => Some(SideView::Search),
        "accounts" => Some(SideView::Accounts),
        _ => None,
    }
}

fn side_view_name(view: SideView) -> &'static str {
    match view {
        SideView::Chats => "chats",
        SideView::Archive => "archive",
        SideView::Search => "search",
        SideView::Accounts => "accounts",
    }
}

fn group_id(n: i32) -> GroupId {
    GroupId(u32::try_from(n).unwrap_or(0))
}

fn tab_id(n: i32) -> TabId {
    TabId(u32::try_from(n).unwrap_or(0))
}

/// `where` of `openChat`: "focused", "beside", "g:<id>" or "g:<id>:left|right|top|bottom";
/// anything else is "focused".
fn at_of(text: &str) -> At {
    match text {
        "beside" => At::Beside,
        _ => {
            let mut parts = text.split(':');
            if parts.next() != Some("g") {
                return At::Focused;
            }
            let Some(id) = parts.next().and_then(|n| n.parse::<u32>().ok()) else {
                return At::Focused;
            };
            match parts.next().and_then(edge_of) {
                Some(edge) => At::Edge(GroupId(id), edge),
                None => At::Group(GroupId(id)),
            }
        }
    }
}

impl qobject::LayoutController {
    fn app_ref(&self) -> Option<Pin<&mut App>> {
        pinned(self.app)
    }

    /// The tabs of a group (made on first ask).
    pub fn tabs_of(mut self: Pin<&mut Self>, group: i32) -> *mut TabListModel {
        let gid = group_id(group);
        let rows = match self.last.as_ref().and_then(|v| v.tabs.get(&gid)) {
            Some(rows) => rows.clone(),
            None => return std::ptr::null_mut(),
        };
        let mut rust = self.as_mut().rust_mut();
        rust.generation += 1;
        let generation = rust.generation;
        let slot = rust.tabs.entry(gid).or_insert_with(|| {
            let mut m = qobject::new_tab_list_model();
            keep_ownership(m.as_mut_ptr());
            if let Some(model) = m.as_mut() {
                models::set_rows(model, generation, rows);
            }
            m
        });
        slot.as_mut_ptr()
    }

    /// Refreshes the models from `view` (diffed in place).
    pub(crate) fn apply_view(mut self: Pin<&mut Self>, view: View) {
        let generation = {
            let mut rust = self.as_mut().rust_mut();
            rust.generation += 1;
            // The rows are known before the models change: a group view made by the change asks
            // for its tabs at once (`tabsOf`).
            rust.last = Some(view.clone());
            rust.generation
        };
        if let Some(m) = pinned(self.groups) {
            models::set_rows(m, generation, view.groups.clone());
        }
        if let Some(m) = pinned(self.dividers) {
            models::set_rows(m, generation, view.dividers.clone());
        }
        if let Some(m) = pinned(self.all_tabs) {
            models::set_rows(m, generation, view.all_tabs.clone());
        }
        let mut rust = self.as_mut().rust_mut();
        for (g, rows) in &view.tabs {
            if let Some(model) = rust.tabs.get_mut(g).and_then(|m| m.as_mut()) {
                models::set_rows(model, generation, rows.clone());
            }
        }
        let alive: BTreeSet<GroupId> = view.tabs.keys().copied().collect();
        rust.tabs.retain(|g, _| alive.contains(g));
        let count = i32::try_from(view.groups.len()).unwrap_or(0);
        let focused = view
            .groups
            .iter()
            .find(|g| g.focused)
            .map_or(0, |g| i32::try_from(g.group.0).unwrap_or(0));
        let chats = view
            .tabs
            .values()
            .flatten()
            .filter(|t| t.kind == "chat")
            .fold(String::from(" "), |acc, t| format!("{acc}{} ", t.conv));
        if self.group_count != count {
            self.as_mut().set_group_count(count);
        }
        let across = i32::try_from(view.across).unwrap_or(1);
        if self.across != across {
            self.as_mut().set_across(across);
        }
        if self.focused_group != focused {
            self.as_mut().set_focused_group(focused);
        }
        let shown = view
            .groups
            .iter()
            .any(|g| g.focused && g.active_kind == "settings");
        if self.settings_shown != shown {
            self.as_mut().set_settings_shown(shown);
        }
        let has = view.tabs.values().flatten().any(|t| t.kind == "settings");
        if self.has_settings != has {
            self.as_mut().set_has_settings(has);
        }
        self.as_mut().apply_details(&view);
        self.as_mut().apply_viewer(&view);
        self.as_mut().apply_search(&view);
        if self.chat_ids.to_string() != chats {
            self.as_mut().set_chat_ids(QString::from(chats.as_str()));
        }
    }

    /// The Search tab's row as properties.
    fn apply_search(mut self: Pin<&mut Self>, view: &View) {
        let row = view.search.as_ref();
        let shown = row.is_some_and(|d| {
            d.shown && view.groups.iter().any(|g| g.focused && g.group == d.group)
        });
        if self.search_shown != shown {
            self.as_mut().set_search_shown(shown);
        }
        if self.has_search != row.is_some() {
            self.as_mut().set_has_search(row.is_some());
        }
        let group = row
            .filter(|d| d.shown)
            .map_or(0, |d| i32::try_from(d.group.0).unwrap_or(0));
        if self.search_group != group {
            self.as_mut().set_search_group(group);
        }
    }

    /// The viewer tab's row as properties.
    fn apply_viewer(mut self: Pin<&mut Self>, view: &View) {
        let row = view.viewer.as_ref();
        let shown = row.is_some_and(|d| {
            d.shown && view.groups.iter().any(|g| g.focused && g.group == d.group)
        });
        if self.viewer_shown != shown {
            self.as_mut().set_viewer_shown(shown);
        }
        if self.has_viewer != row.is_some() {
            self.as_mut().set_has_viewer(row.is_some());
        }
        let group = row
            .filter(|d| d.shown)
            .map_or(0, |d| i32::try_from(d.group.0).unwrap_or(0));
        if self.viewer_group != group {
            self.as_mut().set_viewer_group(group);
        }
    }

    /// The details tab's rows as properties (a bound invokable is never evaluated again).
    fn apply_details(mut self: Pin<&mut Self>, view: &View) {
        let row = view.details.as_ref();
        let shown = row.is_some_and(|d| {
            d.shown && view.groups.iter().any(|g| g.focused && g.group == d.group)
        });
        if self.details_shown != shown {
            self.as_mut().set_details_shown(shown);
        }
        if self.has_details != row.is_some() {
            self.as_mut().set_has_details(row.is_some());
        }
        // The group that holds the tab while it is the shown tab there (0: none).
        let group = row
            .filter(|d| d.shown)
            .map_or(0, |d| i32::try_from(d.group.0).unwrap_or(0));
        if self.details_group != group {
            self.as_mut().set_details_group(group);
        }
        let kind = row.map_or("", |d| d.kind);
        if self.details_kind.to_string() != kind {
            self.as_mut().set_details_kind(QString::from(kind));
        }
        let user = row.map_or("", |d| d.user.as_str());
        if self.details_user.to_string() != user {
            self.as_mut().set_details_user(QString::from(user));
        }
        let numbers = (
            row.map_or(0, |d| d.origin),
            row.map_or(0, |d| d.before_chat),
            row.map_or(0, |d| d.conv),
            row.map_or(0, |d| d.account),
        );
        if self.details_origin != numbers.0 {
            self.as_mut().set_details_origin(numbers.0);
        }
        if self.details_before != numbers.1 {
            self.as_mut().set_details_before(numbers.1);
        }
        if self.details_conv != numbers.2 {
            self.as_mut().set_details_conv(numbers.2);
        }
        if self.details_account != numbers.3 {
            self.as_mut().set_details_account(numbers.3);
        }
    }

    /// `openChat(conv, preview, where)`.
    pub fn open_chat(self: Pin<&mut Self>, conv: i64, preview: bool, at: &QString) {
        let at = at_of(&at.to_string());
        if let Some(app) = self.app_ref() {
            app.open_chat_at(conv, preview, at);
        }
    }

    /// `openChatInto(conv, group, index)`.
    pub fn open_chat_into(self: Pin<&mut Self>, conv: i64, group: i32, index: i32) {
        if conv <= 0 {
            return;
        }
        let index = usize::try_from(index).unwrap_or(0);
        let kind = TabKind::Chat(ConversationId(conv));
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.open_into(kind, group_id(group), index));
        }
    }

    /// `openSettings()`.
    pub fn open_settings(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.open_settings());
        }
    }

    /// `openDetailsOfChat(user)`.
    pub fn open_details_of_chat(self: Pin<&mut Self>, user: &QString) -> QString {
        match self.app_ref() {
            Some(app) => QString::from(app.open_details_of_chat(&user.to_string())),
            None => QString::default(),
        }
    }

    /// `detailsBack()`.
    pub fn details_back(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.details_back());
        }
    }

    /// `closeDetails()`.
    pub fn close_details(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.close_details());
        }
    }

    /// `openViewer(message, attachment, title, icon)`.
    pub fn open_viewer(
        self: Pin<&mut Self>,
        message: i64,
        attachment: i64,
        title: &QString,
        icon: &QString,
    ) {
        let (title, icon) = (title.to_string(), icon.to_string());
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| {
                l.open_viewer(
                    kourier_model::MessageId(message),
                    kourier_model::AttachmentId(attachment),
                    title,
                    icon,
                )
            });
        }
    }

    /// `viewerBack()`.
    pub fn viewer_back(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.viewer_back());
        }
    }

    /// `openSearch(query)`.
    pub fn open_search(self: Pin<&mut Self>, query: &QString) {
        let query = query.to_string();
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.open_search(&query));
        }
    }

    /// `setSearchQuery(query)`.
    pub fn set_search_query(self: Pin<&mut Self>, query: &QString) {
        let query = query.to_string();
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| {
                l.set_search_query(&query);
                Vec::new()
            });
        }
    }

    /// `closeSearchTab()`.
    pub fn close_search_tab(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.close_search());
        }
    }

    /// `closeViewer()`.
    pub fn close_viewer(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.close_viewer());
        }
    }

    /// `retargetDetails(user)`.
    pub fn retarget_details(self: Pin<&mut Self>, user: &QString) {
        let Ok(user) = kourier_model::UserId::parse(&user.to_string()) else {
            return;
        };
        let account = kourier_model::AccountId(self.details_account);
        if self.details_kind.to_string() != "person" {
            return;
        }
        let kind = TabKind::Person { account, user };
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.retarget_details(kind));
        }
    }

    /// `askDetailsPage()`.
    pub fn ask_details_page(self: Pin<&mut Self>) -> bool {
        match self.app_ref() {
            Some(app) => app.ask_details_page(),
            None => false,
        }
    }

    /// Whether chat `conv` has a tab in any group.
    pub fn has_tab(&self, conv: i64) -> bool {
        self.tab_of_chat(conv) != 0
    }

    /// The tab of chat `conv`, 0 for none.
    pub fn tab_of_chat(&self, conv: i64) -> i32 {
        self.last.as_ref().map_or(0, |v| {
            v.tabs
                .values()
                .flatten()
                .find(|t| t.conv == conv && t.kind == "chat")
                .map_or(0, |t| i32::try_from(t.tab.0).unwrap_or(0))
        })
    }

    /// Whether chat `conv` is the shown tab of a group.
    pub fn chat_shown(&self, conv: i64) -> bool {
        self.last.as_ref().is_some_and(|v| {
            v.tabs
                .values()
                .flatten()
                .any(|t| t.conv == conv && t.kind == "chat" && t.active)
        })
    }

    /// The preference `layout` as stored now (tests).
    pub fn saved_text(&self) -> QString {
        let Some(app) = self.app_ref() else {
            return QString::default();
        };
        QString::from(app.saved_layout_text().as_str())
    }

    /// A drag ended: the layout is saved once.
    pub fn end_drag(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.save_layout();
        }
    }

    /// Every group is on screen, or only the focused one.
    pub fn set_all_shown(self: Pin<&mut Self>, shown: bool) {
        if let Some(app) = self.app_ref() {
            app.apply_all_shown(shown);
        }
    }

    /// `pin(tab)`.
    pub fn pin(self: Pin<&mut Self>, tab: i32) {
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.pin(tab_id(tab)));
        }
    }

    /// `show(tab)`: the tab's group takes the focus and shows it, one `apply_pending`
    /// (`activate` already focuses the group).
    pub fn show(self: Pin<&mut Self>, tab: i32) {
        self.activate(tab);
    }

    /// `activate(tab)`.
    pub fn activate(self: Pin<&mut Self>, tab: i32) {
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.activate(tab_id(tab)));
        }
    }

    /// `close(tab)`.
    pub fn close(self: Pin<&mut Self>, tab: i32) {
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.close(tab_id(tab)));
        }
    }

    /// `moveTab(tab, group, index)`: a drag, so the tab is pinned.
    pub fn move_tab(self: Pin<&mut Self>, tab: i32, group: i32, index: i32) {
        let index = usize::try_from(index).unwrap_or(0);
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.move_tab(tab_id(tab), group_id(group), index, true));
        }
    }

    /// `split(tab, group, edge)`.
    pub fn split(self: Pin<&mut Self>, tab: i32, group: i32, edge: &QString) {
        let Some(edge) = edge_of(&edge.to_string()) else {
            return;
        };
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.split(tab_id(tab), group_id(group), edge));
        }
    }

    /// `resize(dividerId, share)`.
    pub fn resize(self: Pin<&mut Self>, divider: &QString, share: f64) {
        let Some(id) = layout::parse_divider_id(&divider.to_string()) else {
            return;
        };
        if let Some(app) = self.app_ref() {
            app.layout_quiet(true, move |l, _, _| l.resize(&id, share));
        }
    }

    /// `dragDivider(dividerId, px)`: the groups move live; nothing is saved until `endDrag()`.
    pub fn drag_divider(self: Pin<&mut Self>, divider: &QString, px: f64) {
        let Some(id) = layout::parse_divider_id(&divider.to_string()) else {
            return;
        };
        if let Some(app) = self.app_ref() {
            app.layout_quiet(false, move |l, area, mins| {
                l.drag_divider(&id, px, area, mins)
            });
        }
    }

    /// `focus(group)`.
    pub fn focus(self: Pin<&mut Self>, group: i32) {
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.focus(group_id(group)));
        }
    }

    /// `swap(a, b)`.
    pub fn swap(self: Pin<&mut Self>, a: i32, b: i32) {
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.swap(group_id(a), group_id(b)));
        }
    }

    /// `cycle(group, mru, forward)`.
    pub fn cycle(self: Pin<&mut Self>, group: i32, mru: bool, forward: bool) {
        let order = if mru { Order::Mru } else { Order::Position };
        if let Some(app) = self.app_ref() {
            app.layout_run(move |l| l.cycle(group_id(group), order, forward));
        }
    }

    /// The tabs of `group` in row order as JSON with their rank in the group's recently-used order
    /// (the keys' and the switcher's read; `[]` for an unknown group).
    pub fn rows_of(&self, group: i32) -> QString {
        let gid = group_id(group);
        let mru: Vec<TabId> = self
            .app_ref()
            .and_then(|app| app.layout.group(gid).map(|g| g.mru.clone()))
            .unwrap_or_default();
        let rows = self.last.as_ref().and_then(|v| v.tabs.get(&gid));
        let out: Vec<serde_json::Value> = rows
            .map(|rows| {
                rows.iter()
                    .map(|t| {
                        serde_json::json!({
                            "tab": t.tab.0,
                            "kind": t.kind,
                            "conv": t.conv,
                            "title": t.title,
                            "avatar": t.avatar,
                            "preview": t.preview,
                            "active": t.active,
                            "mru": mru.iter().position(|m| *m == t.tab).unwrap_or(mru.len()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        QString::from(serde_json::Value::Array(out).to_string().as_str())
    }

    /// `setSideView(view)`: "chats", "archive", "search" or "accounts"; another word is ignored.
    pub fn set_side_view(self: Pin<&mut Self>, view: &QString) {
        let Some(view) = side_view_of(&view.to_string()) else {
            return;
        };
        if let Some(app) = self.app_ref() {
            app.layout_quiet(true, move |l, _, _| l.set_side_view(view));
        }
    }

    /// `setSideShown(shown)`.
    pub fn set_side_shown(self: Pin<&mut Self>, shown: bool) {
        if let Some(app) = self.app_ref() {
            app.layout_quiet(true, move |l, _, _| l.set_side_shown(shown));
        }
    }

    /// `setSideWidth(px)`: whole pixels, 0 = the default.
    pub fn set_side_width(self: Pin<&mut Self>, width: f64) {
        if let Some(app) = self.app_ref() {
            app.layout_quiet(true, move |l, _, _| l.set_side_width(width.round()));
        }
    }

    /// `setSideEdge(at)`: "left" or "right".
    pub fn set_side_edge(self: Pin<&mut Self>, at: &QString) {
        let edge = match at.to_string().as_str() {
            "left" => Edge::Left,
            "right" => Edge::Right,
            _ => return,
        };
        if let Some(app) = self.app_ref() {
            app.layout_quiet(true, move |l, _, _| l.set_side_edge(edge));
        }
    }

    /// The side area's facts follow the layout (with the models).
    pub(crate) fn apply_side(mut self: Pin<&mut Self>, side: layout::SideArea) {
        let view = QString::from(side_view_name(side.view));
        let at = QString::from(if side.at == Edge::Left {
            "left"
        } else {
            "right"
        });
        let same = self.side_view == view
            && self.side_shown == side.shown
            && self.side_width.to_bits() == side.width.to_bits()
            && self.side_at == at;
        if same {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.side_view = view;
            rust.side_shown = side.shown;
            rust.side_width = side.width;
            rust.side_at = at;
        }
        self.side_changed();
    }

    /// `reopenClosed()`.
    pub fn reopen_closed(self: Pin<&mut Self>) {
        if let Some(app) = self.app_ref() {
            app.layout_run(|l| l.reopen_closed());
        }
    }

    /// `setArea(w, h, minW, minH)`: the geometry roles only.
    pub fn set_area(mut self: Pin<&mut Self>, w: f64, h: f64, min_w: f64, min_h: f64) {
        if !(w.is_finite() && h.is_finite() && min_w.is_finite() && min_h.is_finite()) {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.area = Rect {
                x: 0.0,
                y: 0.0,
                w: w.max(0.0),
                h: h.max(0.0),
            };
            rust.mins = Mins {
                group_w: min_w.max(0.0),
                group_h: min_h.max(0.0),
            };
        }
        if let Some(app) = self.app_ref() {
            app.layout_quiet(false, |_, _, _| {});
        }
    }
}

impl App {
    /// The tab of the page of chat `conv`'s person, or of its group, for the layout (`None` when the
    /// chat has no page of its own: a channel, a list, a chat the source does not hold).
    fn details_kind_of(&self, conv: i64, user: &str) -> Option<TabKind> {
        let shared = self.shared.clone()?;
        let header = shared.borrow().source.chat(ConversationId(conv))?;
        if !user.is_empty() {
            let user = kourier_model::UserId::parse(user).ok()?;
            return Some(TabKind::Person {
                account: header.account,
                user,
            });
        }
        if header.is_group {
            return header
                .has_details
                .then_some(TabKind::GroupPage(ConversationId(conv)));
        }
        Some(TabKind::Person {
            account: header.account,
            user: header.peer?,
        })
    }

    /// Asks for the page a request names, as the old panel did (`user` empty: the header's button).
    fn ask_details_page_of(mut self: Pin<&mut Self>, kind: &TabKind, user: &str) -> bool {
        match kind {
            TabKind::GroupPage(_) => self.as_mut().show_group_of_chat(),
            _ if user.is_empty() => self.as_mut().show_person_of_chat(),
            _ => self.as_mut().show_person_in_chat(&QString::from(user)),
        }
    }

    /// The open chat's person or group page as the window's details tab: "new" (the tab opened), "stack"
    /// (the request stacks on the tab that stands beside its chat; the layout stays), "" (refused).
    pub(crate) fn open_details_of_chat(mut self: Pin<&mut Self>, user: &str) -> &'static str {
        let conv = pinned(self.timeline).map_or(0, |t| *t.conversation_id());
        if conv == 0 {
            return "";
        }
        let Some(kind) = self.details_kind_of(conv, user) else {
            return "";
        };
        if !self.as_mut().ask_details_page_of(&kind, user) {
            return "";
        }
        let chat = ConversationId(conv);
        if self.layout.details_stacks_for(chat) {
            return "stack";
        }
        self.layout_run(move |l| l.open_details(kind, Some(chat)));
        "new"
    }

    /// The page of the details tab's subject, asked for again (a restart; a tab shown again).
    pub(crate) fn ask_details_page(mut self: Pin<&mut Self>) -> bool {
        let Some((g, t)) = self.layout.details_tab() else {
            return false;
        };
        let Some(kind) = self
            .layout
            .group(g)
            .and_then(|g| g.tab(t))
            .map(|t| t.kind.clone())
        else {
            return false;
        };
        match kind {
            TabKind::Person { account, user } => self.as_mut().show_person_page(account.0, &user),
            TabKind::GroupPage(conv) => self.as_mut().show_group_page(conv),
            _ => false,
        }
    }

    /// An edit of the composer of chat `conv` (typing, a send, a reply, an edit of a message) keeps the
    /// chat's preview tab as a normal tab (his answer: typing keeps it). Nothing happens, and nothing
    /// is redrawn, for a chat that is not in a preview tab.
    pub(crate) fn pin_chat(self: Pin<&mut Self>, conv: i64) {
        if self
            .layout
            .is_preview_chat(kourier_model::ConversationId(conv))
        {
            self.layout_run(move |l| l.pin_chat(kourier_model::ConversationId(conv)));
        }
    }

    /// One layout operation whose effects change the panes: the source follows through the slot
    /// API, the pool's models follow the source, the models of `App.layout` are refreshed and
    /// the layout is saved (all in `apply_pending`).
    pub(crate) fn layout_run(mut self: Pin<&mut Self>, op: impl FnOnce(&mut Layout) -> Effects) {
        if self.visiting {
            return;
        }
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let fx = op(&mut self.as_mut().rust_mut().layout);
        for op in &fx {
            if let PaneOp::Show { slot, .. } = op {
                self.as_mut().ensure_pool_slot(*slot);
            }
        }
        let ch = self.as_mut().carry_out(&fx, None);
        self.as_mut().sync_arrangement();
        self.as_mut().mirror_effects(&fx);
        let shown = self.shown_all_visible;
        self.as_mut().apply_all_shown(shown);
        let mut st = shared.borrow_mut();
        st.pending.merge(ch);
        st.pending.pane = true;
        st.pending.conversations = true;
        drop(st);
        self.apply_pending();
    }

    /// Makes `new` the layout (the restore): the source shows what it shows through the same
    /// effects, then the models and the preference follow.
    pub(crate) fn layout_install(self: Pin<&mut Self>, new: Layout) {
        self.layout_run(move |l| {
            *l = new;
            kourier_viewmodel::layout::effects_of(l)
        });
    }

    /// An operation on the geometry alone (a divider, the area): no pane changes. `save`:
    /// write the preference (a drag saves once, at its end).
    pub(crate) fn layout_quiet(
        mut self: Pin<&mut Self>,
        save: bool,
        op: impl FnOnce(&mut Layout, Rect, Mins),
    ) {
        if self.visiting {
            return;
        }
        let (area, mins) =
            pinned(self.layout_ctl).map_or((DEFAULT_AREA, DEFAULT_MINS), |l| l.geometry());
        op(&mut self.as_mut().rust_mut().layout, area, mins);
        self.as_mut().refresh_layout_models();
        if save {
            self.save_layout();
        }
    }

    /// Reads the rows of the layout (the chats' facts are the source's own list rows) and
    /// applies them to the models of `App.layout`.
    pub(crate) fn refresh_layout_models(self: Pin<&mut Self>) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let Some(ctl) = pinned(self.layout_ctl) else {
            return;
        };
        let (area, mins) = ctl.geometry();
        let view = {
            let st = shared.borrow();
            layout::view_with_people(
                &self.layout,
                area,
                mins,
                &|ids: &[ConversationId]| st.source.tab_rows(ids),
                &|account, user| {
                    self.person_facts
                        .get(&(account.0, user.as_str().to_owned()))
                        .cloned()
                },
            )
        };
        let side = self.layout.side;
        ctl.apply_view(view);
        if let Some(ctl) = pinned(self.layout_ctl) {
            ctl.apply_side(side);
        }
    }

    /// Carries the pane operations into the pool's models: a slot that shows a chat now takes
    /// its models (the composer's parked files come with it), a freed slot is emptied (its
    /// composer parks the files of the chat it leaves).
    pub(crate) fn mirror_effects(mut self: Pin<&mut Self>, fx: &[PaneOp]) {
        for op in fx {
            match *op {
                PaneOp::Show { slot, conv, .. } => {
                    self.as_mut().in_pane(i32::from(slot), |mut app, _| {
                        let switched = app.as_mut().prepare_open(conv.0);
                        if switched {
                            app.as_mut().refresh_timeline(true);
                        }
                    });
                }
                PaneOp::Drop { slot } => self.as_mut().empty_slot(slot),
                PaneOp::Focus { .. } => {}
            }
        }
    }

    /// Empties the models of pool slot `slot` (kept for the next group in that slot).
    pub(crate) fn empty_slot(self: Pin<&mut Self>, slot: u8) {
        let s = usize::from(slot);
        let (Some(&t), Some(&c)) = (self.pane_timelines.get(s), self.pane_composers.get(s)) else {
            return;
        };
        Self::blank_pane(t, c);
        if let Some(t) = pinned(t) {
            t.set_conversation_id(0);
        }
    }

    /// A pool slot beyond the first two whose model still shows a chat no group of the layout
    /// shows in that slot (the source dropped it by itself: a deleted chat) is emptied.
    pub(crate) fn blank_freed_slots(mut self: Pin<&mut Self>) {
        for s in 2..layout::MAX_GROUPS {
            let Some(shown) = pinned(self.pane_timelines[s]).map(|t| *t.conversation_id()) else {
                continue;
            };
            if shown == 0 {
                continue;
            }
            let holds = self
                .layout
                .group_in_slot(u8::try_from(s).unwrap_or(0))
                .and_then(|g| g.pane_chat())
                .is_some_and(|c| c.0 == shown);
            if !holds {
                self.as_mut().empty_slot(u8::try_from(s).unwrap_or(0));
            }
        }
    }
}
