import QtQuick
import app.kourier

// What the workbench's keys do (L6a, Design §6; VS Code's tab keys): every key acts on the FOCUSED group and leaves the
// keyboard in the composer of the group's shown chat. The `Shortcut`s stay in the window (`MainWindow.qml`: they follow
// `keysActive`); this holds what they call. The layout's operations do the work (`App.layout`); nothing here decides
// what a tab or a group may do.
QtObject {
    id: keys

    // The main window and its switcher.
    required property var win
    required property var switcher

    // The tabs of the focused group in row order, with their `mru` rank (`LayoutController.rowsOf`).
    function rows(): var {
        return JSON.parse(App.layout.rowsOf(App.layout.focusedGroup));
    }

    function activeOf(tabRows: var): var {
        return tabRows.find(r => r.active) ?? null;
    }

    // The group views in reading order.
    function views(): var {
        const out = [];
        const groups = keys.win.workbench?.groups ?? null;
        for (let i = 0; groups !== null && i < groups.count; ++i) {
            const view = groups.itemAt(i);
            if (view !== null) {
                out.push(view);
            }
        }
        return out;
    }

    function focusedAt(views: var): int {
        return views.findIndex(v => v.groupId === App.layout.focusedGroup);
    }

    // The keyboard goes to the composer of the shown chat once the change has been carried out.
    function finish(): void {
        Qt.callLater(keys.win.focusActiveComposer);
    }

    // Ctrl+Tab: the switcher over the focused group (a group of one tab has nothing to switch to).
    function recent(forward: bool): void {
        const tabRows = keys.rows();
        const all = keys.views();
        const at = keys.focusedAt(all);
        if (tabRows.length > 1 && at >= 0) {
            keys.switcher.show(all[at], tabRows, forward);
        }
    }

    // Ctrl+PgDn and Ctrl+PgUp: the next and the previous tab of the row, round.
    function place(forward: bool): void {
        App.layout.cycle(App.layout.focusedGroup, false, forward);
        keys.finish();
    }

    // Alt+1 .. Alt+9: tab `n` of the row, 9 the last.
    function tabNumber(n: int): void {
        const tabRows = keys.rows();
        const row = n >= 9 ? tabRows[tabRows.length - 1] : tabRows[n - 1];
        if (row !== undefined) {
            App.layout.activate(row.tab);
            keys.finish();
        }
    }

    // Ctrl+W: the active tab closes; with no tab open the window closes.
    function closeKey(): void {
        const row = keys.activeOf(keys.rows());
        if (row === null) {
            keys.win.close();
            return;
        }
        keys.win.closeChatTab(row.tab);
    }

    function reopen(): void {
        App.layout.reopenClosed();
        keys.finish();
    }

    // A new group at the right of the last one takes the active tab (only while its group has another tab left).
    function splitLast(all: var, active: var): void {
        App.layout.split(active.tab, all[all.length - 1].groupId, "right");
        keys.finish();
    }

    // Ctrl+1 .. Ctrl+8: group `n` in reading order; one past the last makes a new group with the active tab.
    function groupNumber(n: int): void {
        const all = keys.views();
        if (n <= all.length) {
            App.layout.focus(all[n - 1].groupId);
            keys.finish();
            return;
        }
        const tabRows = keys.rows();
        const active = keys.activeOf(tabRows);
        if (tabRows.length > 1 && active !== null) {
            keys.splitLast(all, active);
        }
    }

    // Ctrl+Alt+Left and Right: the active tab goes to the group at the screen's left or right of the focused one, in
    // the group order (the end of its row): the grid is mirrored in a right-to-left window, where the screen's left is
    // the NEXT group; from the group at the screen's end of the order a new group (the model's "right" edge, the one
    // after the last); from the first, nothing.
    function toGroup(by: int): void {
        const all = keys.views();
        const at = keys.focusedAt(all);
        const active = keys.activeOf(keys.rows());
        const step = keys.win.workbench?.gridMirrored ? -by : by;
        if (at < 0 || active === null || at + step < 0) {
            return;
        }
        if (at + step >= all.length) {
            App.layout.split(active.tab, all[at].groupId, "right");
        } else {
            const there = JSON.parse(App.layout.rowsOf(all[at + step].groupId)).length;
            App.layout.moveTab(active.tab, all[at + step].groupId, there);
        }
        keys.finish();
    }

    // Ctrl+Shift+PgUp and PgDn: the active tab one place left or right in its row.
    function inRow(by: int): void {
        const tabRows = keys.rows();
        const at = tabRows.findIndex(r => r.active);
        if (at >= 0 && at + by >= 0 && at + by < tabRows.length) {
            App.layout.moveTab(tabRows[at].tab, App.layout.focusedGroup, at + by);
            keys.finish();
        }
    }
}
