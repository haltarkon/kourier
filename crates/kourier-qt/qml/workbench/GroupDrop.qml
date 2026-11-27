pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigami as Kirigami
import app.kourier

// What a group takes when a tab or a chat from the list is dropped on it (L5), VS Code's zones: on the tab row the
// tab goes between tabs at the place under the pointer (a thin insertion mark shows where); on the body the middle
// puts it into this group, the left, right, top or bottom quarter (a third of the shorter side at most) opens a new group
// on that side with it (a translucent fill covers the half that group will take; the middle covers the whole group).
// The zones are the pointer's own sides (on screen, also in a mirrored window, where the groups' rectangles are
// mirrored: the layout's first group stands at the right); an edge goes to the layout as the MODEL's edge
// (`modelEdge`: left and right swap while `mirrored`), the tab row's order is the row's. Message drags have another key: they never split (`ChatPage`'s `forwardDrop`). Not in the narrow
// form (one row of every tab, nothing to split onto).
Item {
    id: root

    property int groupId: 0
    property bool narrow: false
    // The workbench is mirrored (`Workbench.gridMirrored`).
    property bool mirrored: false
    // The group's tab row and the repeater of its tab buttons.
    property Item row: null
    property Repeater tabs: null
    // Where the pointer is: "", "row", "middle", "left", "right", "top" or "bottom"; for "row" the place between
    // tabs (`slot`: how many tabs lie before it) and the mark's x.
    property string zone: ""
    property int slot: 0
    property real markAt: 0
    readonly property bool shown: drop.containsDrag && root.zone !== ""
    readonly property real edgeX: Math.min(root.width / 4, Math.min(root.width, root.height) / 3)
    readonly property real edgeY: Math.min(root.height / 4, Math.min(root.width, root.height) / 3)
    readonly property alias dropArea: drop

    // A tab or a chat was dropped here and placed: the keyboard goes to the composer of the group that has the focus now.
    signal composerAsked

    // The zone of group point (`x`, `y`).
    function zoneAt(x: real, y: real): string {
        const top = root.row.mapToItem(root, 0, 0).y;
        if (y < top + root.row.height) {
            return "row";
        }
        const d = {
            "left": x / root.edgeX,
            "right": (root.width - x) / root.edgeX,
            "top": y / root.edgeY,
            "bottom": (root.height - y) / root.edgeY
        };
        const near = Object.keys(d).reduce((a, b) => d[a] <= d[b] ? a : b);
        return d[near] >= 1 ? "middle" : near;
    }

    // How many tabs of the row lie before group x `px`, in the row's own order.
    function slotAt(px: real): int {
        let n = 0;
        for (let i = 0; i < root.tabs.count; ++i) {
            const t = root.tabs.itemAt(i);
            const c = t.mapToItem(root, t.width / 2, 0).x;
            if (root.LayoutMirroring.enabled ? c > px : c < px) {
                n = i + 1;
            }
        }
        return n;
    }

    // The x of the mark before tab `n` (after the last tab for the count), in the row's own direction.
    function markX(n: int): real {
        const last = root.tabs.count - 1;
        if (last < 0) {
            return root.row.mapToItem(root, 0, 0).x;
        }
        const t = root.tabs.itemAt(Math.min(n, last));
        const trailing = n > last;
        const x = t.mapToItem(root, (trailing !== root.LayoutMirroring.enabled) ? t.width : 0, 0).x;
        return Math.max(0, Math.min(root.width, x));
    }

    function hover(x: real, y: real): void {
        root.zone = root.zoneAt(x, y);
        if (root.zone === "row") {
            root.slot = root.slotAt(x);
            root.markAt = root.markX(root.slot);
        }
    }

    // The tab dropped: a tab itself, or the tab a chat has (0: none).
    function tabOf(src: PlaceDrag): int {
        return src.kind === "tab" ? src.ident : App.layout.tabOfChat(src.ident);
    }

    // Into this group before `at` tabs. A tab of this group is taken out first, so its own place is
    // not counted; dropped on the place it has, nothing changes.
    function into(src: PlaceDrag, tab: int, at: int): void {
        if (tab === 0) {
            App.layout.openChat(src.ident, false, "g:" + root.groupId);
            return;
        }
        let index = at;
        if (src.kind === "tab" && src.fromGroup === root.groupId) {
            index = src.fromIndex < at ? at - 1 : at;
            if (index === src.fromIndex) {
                return;
            }
        }
        App.layout.moveTab(tab, root.groupId, index);
    }

    // The model's edge for the pointer's side `zone`.
    function modelEdge(zone: string): string {
        if (root.mirrored && zone === "left") {
            return "right";
        }
        return root.mirrored && zone === "right" ? "left" : zone;
    }

    // Into a new group at the pointer side `zone` of this one, the model edge (the layout refuses a group's only tab onto its own edge).
    function beside(src: PlaceDrag, tab: int, zone: string): void {
        const edge = root.modelEdge(zone);
        if (tab === 0) {
            App.layout.openChat(src.ident, false, "g:" + root.groupId + ":" + edge);
        } else {
            App.layout.split(tab, root.groupId, edge);
        }
    }

    function place(src: PlaceDrag, zone: string): void {
        const tab = root.tabOf(src);
        if (zone === "row" && tab === 0) {
            // A chat without a tab: opened where the mark stood.
            App.layout.openChatInto(src.ident, root.groupId, root.slot);
        } else if (zone === "row") {
            root.into(src, tab, root.slot);
        } else if (zone === "middle") {
            root.into(src, tab, root.tabs.count);
        } else {
            root.beside(src, tab, zone);
        }
        Qt.callLater(root.composerAsked);
    }

    anchors.fill: parent
    z: 100

    DropArea {
        id: drop
        objectName: "placeDrop"

        anchors.fill: parent
        enabled: !root.narrow
        keys: ["application/x-kourier-tab", "application/x-kourier-chat"]
        onEntered: drag => root.hover(drag.x, drag.y)
        onPositionChanged: drag => root.hover(drag.x, drag.y)
        onExited: root.zone = ""
        onDropped: drop => {
            const src = drop.source as PlaceDrag;
            const zone = root.zone;
            root.zone = "";
            if (src !== null && zone !== "") {
                drop.accept(Qt.MoveAction);
                root.place(src, zone);
            }
        }
    }

    // The place between tabs.
    Rectangle {
        objectName: "dropMark"

        visible: root.shown && root.zone === "row"
        x: root.markAt - width / 2
        y: root.row.mapToItem(root, 0, 0).y
        width: 2
        height: root.row.height
        color: Kirigami.Theme.highlightColor
    }

    // The half (a side) or the whole group (the middle) the dropped tab will take.
    Rectangle {
        objectName: "dropShade"

        visible: root.shown && root.zone !== "row"
        x: root.zone === "right" ? root.width / 2 : 0
        y: root.zone === "bottom" ? root.height / 2 : 0
        width: root.zone === "left" || root.zone === "right" ? root.width / 2 : root.width
        height: root.zone === "top" || root.zone === "bottom" ? root.height / 2 : root.height
        color: Qt.alpha(Kirigami.Theme.highlightColor, 0.25)
        border.width: 1
        border.color: Kirigami.Theme.highlightColor
    }
}
