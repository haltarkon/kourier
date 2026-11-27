import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

// What the three viewers (the picture and album viewer, the 3D viewer, its still) share (L8a, design §1: the viewer is
// a TAB). An item, not a popup: the window holds ONE of them and moves it: into the page area of the group that shows
// the viewer tab, or, in Full Window, into the window's top layer (`MainWindow.placeViewer`). It paints its own opaque
// background in the Complementary colour set (set here, on the item that moves, not on a parent it leaves), takes
// every click and wheel turn under it (a plate below the content: what the content does not take stops here, so
// nothing reaches the page under a Full Window viewer), and keeps the old names of the popup: `opened`, `open()`,
// `close()`, `closed`, `contentItem`.
//
// Two ways to end: a HOSTED viewer (the window made it, `hosted`) asks the window (`closeRequested`: the tab's close;
// `leaveRequested`: Back, which shows the tab it came from); the window then calls `finish()` once the layout has no
// viewer tab. A viewer nobody hosts (a test builds one) finishes itself.
FocusScope {
    id: frame

    // Between `open()` and `finish()`: the viewer is on its tab, shown or not (the picture is followed meanwhile).
    property bool opened: false
    // The window holds this item in a tab.
    property bool hosted: false
    // The item stands over the whole window (set by the window).
    property bool fullWindow: false
    // The items the content is put into; its children are laid out in `stage`.
    readonly property alias contentItem: stage
    default property alias content: stage.data
    // The display's pixel ratio and the style hints (Qt.styleHints is typed QObject for qmllint, qml.md).
    readonly property real dpr: Screen.devicePixelRatio
    readonly property var hints: Qt.styleHints

    // The viewer has ended: its item is to be destroyed.
    signal closed
    // The window is asked to close the tab (the close button).
    signal closeRequested
    // The window is asked to go Back (Escape, a click beside the picture).
    signal leaveRequested
    // The window is asked to lift the item over the window, or to put it back.
    signal fullWindowRequested

    function open(): void {
        frame.opened = true;
        frame.visible = true;
    }

    // The tab closes (a hosted viewer) or the viewer ends (one nobody hosts).
    function close(): void {
        if (frame.hosted) {
            frame.closeRequested();
        } else {
            frame.finish();
        }
    }

    function leave(): void {
        if (frame.hosted) {
            frame.leaveRequested();
        } else {
            frame.finish();
        }
    }

    // Escape: out of Full Window first, then Back.
    function stepOut(): void {
        if (frame.fullWindow) {
            frame.fullWindowRequested();
        } else {
            frame.leave();
        }
    }

    function finish(): void {
        if (!frame.opened) {
            return;
        }
        frame.opened = false;
        frame.visible = false;
        frame.closed();
    }

    // The keyboard goes to the viewer.
    function grab(): void {
        stage.forceActiveFocus();
    }

    visible: false
    anchors.fill: parent
    focus: true
    Kirigami.Theme.colorSet: Kirigami.Theme.Complementary
    Kirigami.Theme.inherit: false

    // A held Escape is one press (the key repeats would walk out of Full Window and then back to the origin tab).
    Keys.onEscapePressed: event => {
        if (!event.isAutoRepeat) {
            frame.stepOut();
        }
        event.accepted = true;
    }

    Rectangle {
        anchors.fill: parent
        color: Kirigami.Theme.backgroundColor
    }

    // The plate: below the content, it takes what the content leaves (every button, the wheel, the hover).
    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
        hoverEnabled: true
        onWheel: wheel => wheel.accepted = true
    }

    Item {
        id: stage

        focus: true
        anchors.fill: parent
    }
}
