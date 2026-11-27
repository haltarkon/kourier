//! The models of `App.layout` (L3b): the groups of the grid, the tabs of one group and the
//! dividers. They only mirror the rows of `kourier_viewmodel::layout` and apply their diff.

use cxx_qt_lib::{QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use kourier_viewmodel::diff::RoleSet;
use kourier_viewmodel::layout::{DividerRow, GroupId, GroupRow, TabId, TabRow};

use super::{Store, list_model_glue, role_hash, role_index, row_at};
use crate::bridge::qobject;

const GROUP_ROLES: [&str; 8] = [
    "groupId", "slot", "x", "y", "width", "height", "focused", "kind",
];
const TAB_ROLES: [&str; 11] = [
    "tabId",
    "kind",
    "conversationId",
    "title",
    "avatar",
    "tint",
    "preview",
    "active",
    "unread",
    "groupId",
    "current",
];
const DIVIDER_ROLES: [&str; 5] = ["dividerId", "axis", "x", "y", "length"];

fn id32(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Rust side of `GroupListModel`.
#[derive(Default)]
pub struct GroupsRust {
    pub(crate) count: i32,
    pub(crate) store: Store<GroupRow, GroupQt>,
}

/// One group row as Qt values.
pub struct GroupQt {
    id: i32,
    slot: i32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    focused: bool,
    kind: QString,
}

impl GroupQt {
    fn from_view(v: &GroupRow) -> Self {
        Self {
            id: id32(v.group.0),
            slot: i32::from(v.slot),
            x: v.x,
            y: v.y,
            w: v.w,
            h: v.h,
            focused: v.focused,
            kind: QString::from(v.active_kind),
        }
    }

    fn changed_roles(a: &GroupRow, b: &GroupRow) -> RoleSet {
        GroupRow::changed_roles(a, b)
    }

    fn key(v: &GroupRow) -> GroupId {
        v.group
    }
}

impl qobject::GroupListModel {
    /// `QAbstractItemModel::data`.
    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let (Some(row), Some(role)) = (
            row_at(&self.store, index),
            role_index(role, GROUP_ROLES.len()),
        ) else {
            return QVariant::default();
        };
        match role {
            0 => QVariant::from(&row.id),
            1 => QVariant::from(&row.slot),
            2 => QVariant::from(&row.x),
            3 => QVariant::from(&row.y),
            4 => QVariant::from(&row.w),
            5 => QVariant::from(&row.h),
            6 => QVariant::from(&row.focused),
            _ => QVariant::from(&row.kind),
        }
    }

    /// `QAbstractItemModel::rowCount`.
    pub fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            0
        } else {
            i32::try_from(self.store.qt.len()).unwrap_or(i32::MAX)
        }
    }

    /// `QAbstractItemModel::roleNames`.
    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        role_hash(&GROUP_ROLES)
    }
}

list_model_glue!(qobject::GroupListModel, GroupRow, GroupQt, GroupId);

/// Rust side of `TabListModel`.
#[derive(Default)]
pub struct TabsRust {
    pub(crate) count: i32,
    pub(crate) store: Store<TabRow, TabQt>,
}

/// One tab row as Qt values.
pub struct TabQt {
    id: i32,
    kind: QString,
    conv: i64,
    title: QString,
    avatar: QString,
    tint: QString,
    preview: bool,
    active: bool,
    unread: i32,
    group: i32,
    current: bool,
}

impl TabQt {
    fn from_view(v: &TabRow) -> Self {
        Self {
            id: id32(v.tab.0),
            kind: QString::from(v.kind),
            conv: v.conv,
            title: QString::from(v.title.as_str()),
            avatar: QString::from(v.avatar.as_str()),
            tint: QString::from(v.tint.as_str()),
            preview: v.preview,
            active: v.active,
            unread: i32::try_from(v.unread).unwrap_or(i32::MAX),
            group: id32(v.group.0),
            current: v.current,
        }
    }

    fn changed_roles(a: &TabRow, b: &TabRow) -> RoleSet {
        TabRow::changed_roles(a, b)
    }

    fn key(v: &TabRow) -> TabId {
        v.tab
    }
}

impl qobject::TabListModel {
    /// `QAbstractItemModel::data`.
    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let (Some(row), Some(role)) = (
            row_at(&self.store, index),
            role_index(role, TAB_ROLES.len()),
        ) else {
            return QVariant::default();
        };
        match role {
            0 => QVariant::from(&row.id),
            1 => QVariant::from(&row.kind),
            2 => QVariant::from(&row.conv),
            3 => QVariant::from(&row.title),
            4 => QVariant::from(&row.avatar),
            5 => QVariant::from(&row.tint),
            6 => QVariant::from(&row.preview),
            7 => QVariant::from(&row.active),
            8 => QVariant::from(&row.unread),
            9 => QVariant::from(&row.group),
            _ => QVariant::from(&row.current),
        }
    }

    /// `QAbstractItemModel::rowCount`.
    pub fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            0
        } else {
            i32::try_from(self.store.qt.len()).unwrap_or(i32::MAX)
        }
    }

    /// `QAbstractItemModel::roleNames`.
    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        role_hash(&TAB_ROLES)
    }
}

list_model_glue!(qobject::TabListModel, TabRow, TabQt, TabId);

/// Rust side of `DividerListModel`.
#[derive(Default)]
pub struct DividersRust {
    pub(crate) count: i32,
    pub(crate) store: Store<DividerRow, DividerQt>,
}

/// One divider row as Qt values.
pub struct DividerQt {
    id: QString,
    axis: QString,
    x: f64,
    y: f64,
    length: f64,
}

impl DividerQt {
    fn from_view(v: &DividerRow) -> Self {
        Self {
            id: QString::from(v.id.as_str()),
            axis: QString::from(v.axis),
            x: v.x,
            y: v.y,
            length: v.length,
        }
    }

    fn changed_roles(a: &DividerRow, b: &DividerRow) -> RoleSet {
        DividerRow::changed_roles(a, b)
    }

    fn key(v: &DividerRow) -> String {
        v.id.clone()
    }
}

impl qobject::DividerListModel {
    /// `QAbstractItemModel::data`.
    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let (Some(row), Some(role)) = (
            row_at(&self.store, index),
            role_index(role, DIVIDER_ROLES.len()),
        ) else {
            return QVariant::default();
        };
        match role {
            0 => QVariant::from(&row.id),
            1 => QVariant::from(&row.axis),
            2 => QVariant::from(&row.x),
            3 => QVariant::from(&row.y),
            _ => QVariant::from(&row.length),
        }
    }

    /// `QAbstractItemModel::rowCount`.
    pub fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            0
        } else {
            i32::try_from(self.store.qt.len()).unwrap_or(i32::MAX)
        }
    }

    /// `QAbstractItemModel::roleNames`.
    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        role_hash(&DIVIDER_ROLES)
    }
}

list_model_glue!(qobject::DividerListModel, DividerRow, DividerQt, String);
