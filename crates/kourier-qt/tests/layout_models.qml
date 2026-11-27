
import QtQuick
import QtQml
import app.kourier

// App.layout on the real core over the fake network (L3b): the pane pool by slot, the models of
// the grid, the counted signals, the effects on the source's panes.
//
// THE OLD TWO-PANE INVOKABLES (openConversation, openInSplit, closePane, ...) are NOT used here:
// they cut the shared Layout to two groups of one tab each. Everything goes through App.layout.
Item {
    id: test

    property string step: "start"
    property var ids: []
    property real g1: 0
    property real g2: 0
    property real g3: 0
    property real g4: 0
    property var pool2: null
    property real tab5: 0
    property int tabInserted: 0
    property int tabRemoved: 0
    property int tabResets: 0
    property int tabChanged: 0
    property int groupRows: 0
    property var groupRoles: []
    property var dividerRoles: []
    property int dividerRows: 0

    function fail(msg: string): void {
        console.error("FAIL [" + step + "]: " + msg);
        Qt.exit(1);
    }

    function ready(model: var, id: real): bool {
        return model !== null && model.conversationId === id && !model.loading && model.count > 0;
    }

    Instantiator {
        id: convs
        model: App.conversations
        delegate: QtObject {
            required property real conversationId
            required property bool isGroup
        }
    }

    // The rows of a model as an array of objects (one per row, the roles asked for).
    function rows(model: var, roles: var): var {
        const maker = Qt.createQmlObject(
            'import QtQml; Instantiator { delegate: QtObject { required property var model } }', test);
        maker.model = model;
        const out = [];
        for (let i = 0; i < maker.count; ++i) {
            const row = {};
            for (const r of roles) row[r] = maker.objectAt(i).model[r];
            out.push(row);
        }
        maker.destroy();
        return out;
    }

    function groupRowsNow(): var {
        return rows(App.layout.groups, ["groupId", "slot", "x", "y", "width", "height", "focused", "kind"]);
    }

    function tabsNow(group: real): var {
        return rows(App.layout.tabsOf(group), ["tabId", "kind", "conversationId", "title", "active", "preview", "unread"]);
    }

    function groupOfSlot(slot: real): real {
        for (const g of groupRowsNow()) if (g.slot === slot) return g.groupId;
        return -1;
    }

    // The proof of C++ ownership: the models taken into JS variables and let go are still
    // alive after the collector ran (a JavaScriptOwnership object would be deleted: a double
    // free with Rust's UniquePtr).
    function gcProof(group: real): void {
        let m = App.paneTimeline(2);
        let c = App.paneComposer(2);
        let t = App.layout.tabsOf(group);
        let gm = App.layout.groups;
        gone = 0;
        for (const o of [m, c, t, gm]) {
            const w = Qt.createQmlObject('import QtQml; Connections { function onDestroyed() { test.gone += 1; } }', test);
            w.target = o;
            guards.push(w);
        }
        m = null; c = null; t = null; gm = null;
        gc();
        gc();
    }
    property int gone: 0
    property var guards: []

    Connections {
        target: App.layout.groups
        function onDataChanged(top: var, bottom: var, roles: var): void {
            test.groupRows += 1;
            test.groupRoles = test.groupRoles.concat(roles);
        }
    }

    Connections {
        target: App.layout.dividers
        function onDataChanged(top: var, bottom: var, roles: var): void {
            test.dividerRows += 1;
            test.dividerRoles = test.dividerRoles.concat(roles);
        }
    }

    // Counts the structure signals of two tab models while they are connected.
    property var watched: []
    function watch(model: var): void {
        const c = Qt.createQmlObject('import QtQml; Connections { property int inserted: 0; property int removed: 0; property int resets: 0; property int changed: 0; function onRowsInserted() { inserted += 1; } function onRowsRemoved() { removed += 1; } function onModelReset() { resets += 1; } function onDataChanged() { changed += 1; } }', test);
        c.target = model;
        watched.push({ w: c, c: c });
    }

    Timer {
        interval: 20
        repeat: true
        running: true
        onTriggered: {
            switch (test.step) {
            case "start":
                if (!App.loaded) return;
                App.ready();
                App.login.start("Fake");
                test.step = "input";
                return;
            case "input":
                if (App.login.kind === "failed") return fail(App.login.error);
                if (App.login.kind !== "input") return;
                App.login.submit();
                test.step = "qr";
                return;
            case "qr":
                if (App.login.kind === "failed") return fail(App.login.error);
                if (App.login.kind !== "done") return;
                test.step = "list";
                return;
            case "list":
                if (!App.hasAccounts || convs.count < 15) return;
                for (let i = 0; i < 8; ++i) test.ids.push(convs.objectAt(i).conversationId);
                if (App.layout.groups.count !== 1) return fail("the empty layout has one group, got " + App.layout.groups.count);
                if (App.paneTimeline(0) !== App.timeline || App.paneComposer(0) !== App.composer) return fail("with one group App.timeline and App.composer are slot 0's");
                if (App.paneTimeline(2) !== null || App.paneTimeline(8) !== null || App.paneTimeline(-1) !== null) return fail("slots not made, or out of range, are null");
                test.step = "open1";
                return;
            case "open1": {
                App.layout.openChat(test.ids[0], false, "focused");
                App.layout.openChat(test.ids[1], false, "beside");
                App.layout.openChat(test.ids[2], false, "beside");
                const gs = test.groupRowsNow();
                if (gs.length !== 3) return fail("three groups, got " + gs.length);
                test.g1 = gs[0].groupId; test.g2 = gs[1].groupId; test.g3 = gs[2].groupId;
                if (gs[0].slot !== 0 || gs[1].slot !== 1 || gs[2].slot !== 2) return fail("slots 0, 1, 2");
                if (!gs[2].focused || gs[0].focused) return fail("the new group is focused");
                if (gs[2].kind !== "chat") return fail("kind chat");
                if (App.layout.dividers.count !== 2) return fail("two dividers, got " + App.layout.dividers.count);
                test.step = "pool";
                return;
            }
            case "pool": {
                if (!test.ready(App.paneTimeline(2), test.ids[2])) return;
                if (App.paneTimeline(2) === App.paneTimeline(1)) return fail("slot 2 has a model of its own");
                if (App.paneComposer(2) === App.paneComposer(0)) return fail("slot 2 has a composer of its own");
                if (!test.ready(App.paneTimeline(0), test.ids[0]) || !test.ready(App.paneTimeline(1), test.ids[1])) return;
                if (App.timeline !== App.paneTimeline(2)) return fail("App.timeline is the focused group's slot 2");
                test.pool2 = App.paneTimeline(2);
                const t = test.tabsNow(test.g3);
                if (t.length !== 1 || t[0].conversationId !== test.ids[2] || t[0].kind !== "chat") return fail("the third group's one tab");
                if (t[0].title === "") return fail("the tab has the chat's title");
                test.gcProof(test.g3);
                test.step = "afterGc";
                return;
            }
            case "afterGc": {
                if (test.gone !== 0) return fail("the collector deleted " + test.gone + " models it does not own");
                if (App.paneTimeline(2) !== test.pool2) return fail("the pool model is the same object after gc");
                if (App.paneTimeline(2).conversationId !== test.ids[2]) return fail("the pool model is usable after gc");
                if (App.layout.tabsOf(test.g3).count !== 1) return fail("the tab model is usable after gc");
                if (App.layout.groups.count !== 3) return fail("the groups model is usable after gc");
                if (App.layout.allTabs.count !== 3 || App.layout.across !== 3) return fail("the all-tabs model is usable after gc, three across");
                if (App.paneComposer(2).attachmentCount !== 0) return fail("the composer is usable after gc");
                // Parked files: a file added in slot 2's composer.
                if (App.paneComposer(2).addFiles(["@F1@"]) !== 1) return fail("a file added to slot 2's composer");
                test.step = "files";
                return;
            }
            case "files":
                if (App.paneComposer(2).attachmentCount !== 1) return;
                if (App.paneComposer(0).attachmentCount !== 0 || App.paneComposer(1).attachmentCount !== 0) return fail("other composers unchanged");
                {
                    const t = test.tabsNow(test.g3);
                    App.layout.close(t[0].tabId);
                }
                test.step = "closed3";
                return;
            case "closed3":
                if (App.layout.groups.count !== 2) return fail("closing the last tab of group 3 removes it, got " + App.layout.groups.count);
                if (App.paneTimeline(2) !== test.pool2) return fail("a freed slot keeps its model");
                if (App.paneTimeline(2).conversationId !== 0 || App.paneTimeline(2).count !== 0) return fail("a freed slot is emptied");
                if (App.layout.tabsOf(test.g3) !== null) return fail("a gone group has no tab model");
                // The chat comes back in a group of slot 0: its files follow it from slot 2's composer.
                App.layout.openChat(test.ids[2], false, "g:" + test.g1);
                test.step = "filesFollow";
                return;
            case "filesFollow":
                if (!test.ready(App.paneTimeline(0), test.ids[2])) return;
                if (App.paneComposer(0).attachmentCount !== 1) return fail("the files followed their chat into slot 0, got " + App.paneComposer(0).attachmentCount);
                if (App.paneComposer(2).attachmentCount !== 0) return fail("slot 2's composer let them go");
                // Back: the tab of chat 3 in group 1 closes, the files park in slot 0's composer.
                test.step = "reuse";
                return;
            case "reuse": {
                // Group 1 now has two tabs (chat 1 and chat 3). A fourth group takes slot 2 again.
                const t1 = test.tabsNow(test.g1);
                if (t1.length !== 2) return fail("group 1 has two tabs, got " + t1.length);
                App.layout.openChat(test.ids[3], false, "g:" + test.g2 + ":bottom");
                const gs = test.groupRowsNow();
                if (gs.length !== 3) return fail("three groups again, got " + gs.length);
                test.g4 = gs[gs.length - 1].groupId;
                for (const g of gs) if (g.slot === 2) test.g4 = g.groupId;
                if (test.groupOfSlot(2) < 0) return fail("a group in slot 2");
                if (App.paneTimeline(2) !== test.pool2) return fail("the next group in slot 2 reuses the same model object");
                test.step = "reused";
                return;
            }
            case "reused":
                if (!test.ready(App.paneTimeline(2), test.ids[3])) return;
                if (App.timeline !== App.paneTimeline(2)) return fail("the new group is in hand");
                test.step = "signals";
                return;
            case "signals": {
                // setArea changes only geometry roles of groups and dividers, no structure.
                test.groupRows = 0; test.groupRoles = []; test.dividerRows = 0; test.dividerRoles = [];
                test.watch(App.layout.groups);
                test.watch(App.layout.dividers);
                App.layout.setArea(1000, 700, 100, 100);
                if (test.groupRows < 1 || test.dividerRows < 1) return fail("a new area moved groups and dividers");
                for (const r of test.groupRoles) if (r < 259 || r > 262) return fail("group role " + r + " is not geometry");
                for (const r of test.dividerRoles) if (r < 259 || r > 261) return fail("divider role " + r + " is not geometry");
                const w = test.watched;
                for (const x of w) if (x.w.inserted || x.w.removed || x.w.resets) return fail("setArea changed the structure");
                for (const x of w) x.c.destroy();
                test.watched = [];
                // The same area again changes nothing.
                test.groupRows = 0; test.dividerRows = 0;
                App.layout.setArea(1000, 700, 100, 100);
                if (test.groupRows || test.dividerRows) return fail("an unchanged area emits nothing");
                test.step = "move";
                return;
            }
            case "move": {
                // Group 1 holds chats 1 and 3 (two tabs): moving chat 3's tab into group 2 is one
                // remove in group 1's tab model and one insert in group 2's, none elsewhere.
                const t1 = test.tabsNow(test.g1);
                const mover = t1.find(r => r.conversationId === test.ids[2]);
                if (!mover) return fail("chat 3's tab is in group 1");
                test.watch(App.layout.tabsOf(test.g1));
                test.watch(App.layout.tabsOf(test.g2));
                test.watch(App.layout.tabsOf(test.g4));
                test.watch(App.layout.groups);
                App.layout.moveTab(mover.tabId, test.g2, 1);
                const w = test.watched.map(x => x.w);
                if (w[0].removed !== 1 || w[0].inserted !== 0 || w[0].resets !== 0) return fail("group 1: one remove, got " + w[0].removed + "/" + w[0].inserted);
                if (w[1].inserted !== 1 || w[1].removed !== 0 || w[1].resets !== 0) return fail("group 2: one insert, got " + w[1].removed + "/" + w[1].inserted);
                if (w[2].inserted || w[2].removed || w[2].resets) return fail("group 4 untouched in structure");
                if (w[3].inserted || w[3].removed || w[3].resets) return fail("the groups did not change in structure");
                for (const x of test.watched) x.c.destroy();
                test.watched = [];
                const t2 = test.tabsNow(test.g2);
                if (t2.length !== 2 || t2[1].conversationId !== test.ids[2] || !t2[1].active) return fail("the moved tab is second and shown in group 2");
                test.step = "moved";
                return;
            }
            case "moved":
                if (!test.ready(App.paneTimeline(1), test.ids[2])) return;
                if (test.tabsNow(test.g1).length !== 1) return fail("group 1 is back to one tab");
                test.step = "effects";
                return;
            case "effects": {
                // focus moves the pane in hand; close drops the pane of the group's slot.
                App.layout.focus(test.g1);
                if (App.timeline !== App.paneTimeline(0)) return fail("focus moved App.timeline to slot 0");
                const s4 = test.groupRowsNow().find(g => g.groupId === test.g4).slot;
                if (App.paneTimeline(s4).conversationId !== test.ids[3]) return fail("the fourth group's pane shows its chat");
                const t4 = test.tabsNow(test.g4);
                App.layout.close(t4[0].tabId);
                if (App.paneTimeline(s4).conversationId !== 0) return fail("closing the tab dropped the pane");
                if (App.layout.groups.count !== 2) return fail("group 4 went, got " + App.layout.groups.count);
                if (App.timeline !== App.paneTimeline(0)) return fail("the focus stays on group 1");
                console.warn("PASS");
                Qt.exit(0);
                return;
            }
            }
        }
    }

    Timer {
        interval: 90000
        running: true
        onTriggered: fail("timeout at " + test.step)
    }
}
