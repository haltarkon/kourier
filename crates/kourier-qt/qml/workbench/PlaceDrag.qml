pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

// A tab, or a chat of the list, dragged onto a group of the workbench (L5). ONE item for the window (`MainWindow`'s
// `placeDragItem`, reached by the handlers as `Dragging.carrier`); while a drag runs it stands at the pointer and its
// `Drag` carries the id to the groups' drop areas (`GroupDrop`) under its own key: a tab under `tabKey`, a chat
// under `chatKey`. It carries an id only, never a chat's name or number as data (the card beside the pointer shows
// the title as plain text). `PlaceDragger` starts, moves and ends it; Escape cancels it.
Item {
    id: root
    objectName: "placeDrag"

    readonly property string tabKey: "application/x-kourier-tab"
    readonly property string chatKey: "application/x-kourier-chat"

    // What is carried: "tab" (`ident` the tab's id; it comes from the tab row of group `fromGroup` at `fromIndex`) or
    // "chat" (`ident` the conversation's id).
    property string kind: ""
    property real ident: 0
    property string title: ""
    property int fromGroup: 0
    property int fromIndex: -1
    readonly property bool dragging: root.Drag.active
    // Escape was pressed: the release that follows drops nothing.
    property bool escaped: false
    // How many drags a group took, and how many ended without one (tests).
    property int taken: 0
    property int missed: 0

    width: 0
    height: 0
    z: 1000
    visible: root.dragging

    Drag.dragType: Drag.Internal
    Drag.source: root
    Drag.supportedActions: Qt.MoveAction
    Drag.proposedAction: Qt.MoveAction

    // Starts a drag at `scene` (a scene position).
    function start(what: string, id: real, name: string, group: int, index: int, scene: point): void {
        if (root.Drag.active || id === 0) {
            return;
        }
        root.kind = what;
        root.ident = id;
        root.title = name;
        root.fromGroup = group;
        root.fromIndex = index;
        root.escaped = false;
        root.Drag.keys = [what === "tab" ? root.tabKey : root.chatKey];
        root.move(scene);
        root.Drag.active = true;
    }

    // The pointer moved to `scene`.
    function move(scene: point): void {
        const p = root.parent.mapFromItem(null, scene.x, scene.y);
        root.x = p.x;
        root.y = p.y;
    }

    // Escape: the drag ends where it is, nothing is dropped.
    function cancel(): void {
        if (root.Drag.active) {
            root.escaped = true;
            root.Drag.cancel();
            root.Drag.active = false;
            root.missed += 1;
        }
    }

    // Ends the drag: a drop where the pointer is (`drop`), else nothing. True when a group took it.
    function finish(drop: bool): bool {
        let took = false;
        if (root.Drag.active) {
            if (drop) {
                took = root.Drag.drop() !== Qt.IgnoreAction;
            } else {
                root.Drag.cancel();
            }
            root.Drag.active = false;
            if (took) {
                root.taken += 1;
            } else {
                root.missed += 1;
            }
        }
        root.kind = "";
        root.ident = 0;
        root.title = "";
        return took;
    }

    Shortcut {
        sequences: ["Escape"]
        enabled: root.dragging
        onActivated: root.cancel()
    }

    // The card: beside the pointer, on its trailing side.
    Rectangle {
        id: card
        objectName: "placeDragCard"

        Kirigami.Theme.colorSet: Kirigami.Theme.View
        Kirigami.Theme.inherit: false

        x: root.LayoutMirroring.enabled ? -width - Kirigami.Units.largeSpacing : Kirigami.Units.largeSpacing
        y: Kirigami.Units.largeSpacing
        width: cardLabel.implicitWidth + Kirigami.Units.largeSpacing * 2
        height: cardLabel.implicitHeight + Kirigami.Units.smallSpacing * 2
        radius: Kirigami.Units.cornerRadius
        color: Kirigami.Theme.backgroundColor
        border.width: 1
        border.color: Style.frame(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, Kirigami.Theme.frameContrast)

        QQC2.Label {
            id: cardLabel
            objectName: "placeDragText"

            anchors.centerIn: parent
            textFormat: Text.PlainText
            elide: Text.ElideRight
            text: Style.plain(root.title)
        }
    }
}
