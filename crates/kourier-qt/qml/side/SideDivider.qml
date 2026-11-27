import QtQuick
import org.kde.kirigami as Kirigami
import app.kourier

// The divider between the side area and the workbench (L6b): a thin line with a wider hit area, the horizontal resize
// cursor, an accessible name; a drag, or the arrow keys when it has the keyboard (a grid unit each), set the side
// area's width. A double click puts back the default. The window owns the width: `moved(w)` while dragging (live,
// nothing is saved), `committed(w)` at the end of a drag and for a key step, `reset()` for the double click.
Item {
    id: divider

    // The side area's width now, and the least and most it may have.
    property real current: 0
    property real least: 0
    property real most: 0
    // The side area is at the right edge (L6c): a drag to the left makes it wider.
    property bool atRight: false
    readonly property real mirror: (divider.LayoutMirroring.enabled !== divider.atRight) ? -1 : 1
    // The width at the press of a drag.
    property real startWidth: 0
    // The last width a drag reached.
    property real lastWidth: 0
    readonly property bool dragging: area.dragging
    readonly property var hints: Qt.styleHints

    signal moved(real width)
    signal committed(real width)
    signal reset

    width: Kirigami.Units.smallSpacing * 2
    activeFocusOnTab: true
    Accessible.role: Accessible.Splitter
    Accessible.name: L10n.i18nc("@info accessible, the grab bar between the side area and the pages", "Side area width")
    Accessible.description: L10n.i18nc("@info accessible", "Move it with the arrow keys or the mouse. Double click puts back the usual width.")

    function clamp(w: real): real {
        return Math.round(Math.max(divider.least, Math.min(divider.most, w)));
    }

    // At rest the edge's line is the column's own separator right beside it; a line here too drew a double one. The
    // divider shows itself only under the pointer, while dragged or with the keyboard.
    Rectangle {
        anchors.left: divider.atRight ? parent.left : undefined
        anchors.right: divider.atRight ? undefined : parent.right
        width: 2
        height: parent.height
        visible: divider.activeFocus || area.containsMouse || area.pressed
        color: Kirigami.Theme.highlightColor
    }

    // A MouseArea, not pointer handlers: the divider lies over the list column's edge, and a handler's press also
    // reaches the row under it, whose drag (`PlaceDragger`, L5) takes the grab over and whose click a double click
    // would make. The area takes the press, so nothing under it sees one, and keeps the grab (`preventStealing`).
    // The drag is measured in the window (the divider moves with the width it sets).
    MouseArea {
        id: area

        property real pressX: 0
        property bool dragging: false

        function windowX(x: real): real {
            return area.mapToItem(null, x, 0).x;
        }

        anchors.fill: parent
        acceptedButtons: Qt.LeftButton
        hoverEnabled: true
        preventStealing: true
        cursorShape: Qt.SizeHorCursor
        onPressed: mouse => {
            area.pressX = area.windowX(mouse.x);
            area.dragging = false;
            divider.startWidth = divider.current;
            divider.lastWidth = divider.current;
            divider.forceActiveFocus(Qt.MouseFocusReason);
        }
        onPositionChanged: mouse => {
            if (!area.pressed) {
                return;
            }
            const moved = area.windowX(mouse.x) - area.pressX;
            if (!area.dragging && Math.abs(moved) < divider.hints.startDragDistance) {
                return;
            }
            area.dragging = true;
            divider.lastWidth = divider.clamp(divider.startWidth + divider.mirror * moved);
            divider.moved(divider.lastWidth);
        }
        onReleased: {
            if (area.dragging) {
                area.dragging = false;
                divider.committed(divider.lastWidth);
            }
        }
        onCanceled: {
            if (area.dragging) {
                area.dragging = false;
                divider.committed(divider.lastWidth);
            }
        }
        onDoubleClicked: divider.reset()
    }

    Keys.onPressed: event => {
        const step = Kirigami.Units.gridUnit * divider.mirror;
        if (event.key === Qt.Key_Right || event.key === Qt.Key_Left) {
            const dir = event.key === Qt.Key_Right ? 1 : -1;
            divider.committed(divider.clamp(divider.current + dir * step));
            event.accepted = true;
        } else if (event.key === Qt.Key_Home) {
            divider.reset();
            event.accepted = true;
        }
    }
}
