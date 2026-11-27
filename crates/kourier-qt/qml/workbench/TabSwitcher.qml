pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The tab switcher of Ctrl+Tab (L6a, Design §6; Kate's document switcher): a small popup over the focused group that lists
// its tabs, most recently used first, with the second one chosen. While Ctrl is held every Tab moves the choice down
// (Shift+Tab up); letting Ctrl go shows the chosen tab; Escape and a click outside end it without; a click on a row shows
// that tab. The popup takes the keyboard while it stands (the window's own keys stand aside in an overlay) and gives it
// back when it closes.
QQC2.Popup {
    id: switcher

    // The tab chosen (the release of Ctrl, Return, a click): the window shows it.
    signal picked(int tab)

    // The tabs in the order shown (the rows of `App.layout.rowsOf`, most recently used first) and the chosen one.
    property var order: []
    property int selected: 0
    readonly property alias list: rows

    // Opens over `view` (a group) with its tabs `tabRows`; `forward` chooses the second tab, backward the last.
    function show(view: Item, tabRows: var, forward: bool): void {
        switcher.parent = view;
        switcher.order = tabRows.slice().sort((a, b) => a.mru - b.mru);
        switcher.selected = forward ? Math.min(1, switcher.order.length - 1) : switcher.order.length - 1;
        switcher.open();
    }

    function move(by: int): void {
        const n = switcher.order.length;
        switcher.selected = (switcher.selected + by + n) % n;
    }

    function pick(at: int): void {
        const row = switcher.order[at];
        switcher.close();
        if (row !== undefined) {
            switcher.picked(row.tab);
        }
    }

    // Tab and Shift+Tab (with or without Ctrl) and the arrows move, Return shows; the release of Ctrl shows too.
    function keyDown(event: var): void {
        event.accepted = true;
        switch (event.key) {
        case Qt.Key_Tab:
        case Qt.Key_Down:
            switcher.move(1);
            break;
        case Qt.Key_Backtab:
        case Qt.Key_Up:
            switcher.move(-1);
            break;
        case Qt.Key_Return:
        case Qt.Key_Enter:
            switcher.pick(switcher.selected);
            break;
        default:
            event.accepted = false;
        }
    }

    function keyUp(event: var): void {
        if (event.key === Qt.Key_Control && !event.isAutoRepeat) {
            event.accepted = true;
            switcher.pick(switcher.selected);
        }
    }

    objectName: "tabSwitcher"
    // No exit transition: a style's fade (`org.kde.desktop`) kept the closing switcher holding the keyboard, and at its end Qt
    // gave the focus to the window's content, which undid the shown tab's focus (`WorkbenchKeys.finish`) and ate a quick Ctrl+W.
    exit: null
    modal: false
    focus: true
    closePolicy: QQC2.Popup.CloseOnEscape | QQC2.Popup.CloseOnPressOutside
    padding: Kirigami.Units.smallSpacing
    width: Math.min(Kirigami.Units.gridUnit * 22, Math.max(0, (parent?.width ?? 0) - Kirigami.Units.gridUnit * 2))
    x: Math.round(((parent?.width ?? 0) - width) / 2)
    y: Kirigami.Units.gridUnit * 3

    contentItem: ListView {
        id: rows

        objectName: "tabSwitcherList"
        focus: true
        implicitHeight: Math.min(contentHeight, Kirigami.Units.gridUnit * 20)
        model: switcher.order
        currentIndex: switcher.selected
        clip: true
        interactive: false
        highlightMoveDuration: 0
        Accessible.role: Accessible.List
        Accessible.name: L10n.i18nc("@title:window accessible name of the tab switcher", "Switch Tab")
        Keys.onPressed: event => switcher.keyDown(event)
        Keys.onReleased: event => switcher.keyUp(event)

        delegate: QQC2.ItemDelegate {
            id: row

            required property var modelData
            required property int index
            readonly property string label: Style.plain(row.modelData.title)

            width: ListView.view.width
            highlighted: row.index === switcher.selected
            focusPolicy: Qt.NoFocus
            objectName: "switcherRow-" + row.modelData.tab
            Accessible.role: Accessible.ListItem
            Accessible.name: row.label
            Accessible.selected: row.highlighted
            onClicked: switcher.pick(row.index)

            contentItem: RowLayout {
                spacing: Kirigami.Units.smallSpacing

                Avatar {
                    visible: row.modelData.kind === "chat"
                    name: row.modelData.title
                    source: row.modelData.kind === "chat" ? row.modelData.avatar : ""
                    implicitWidth: Kirigami.Units.iconSizes.smallMedium
                    implicitHeight: Kirigami.Units.iconSizes.smallMedium
                }
                QQC2.Label {
                    text: row.label
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: row.highlighted ? Kirigami.Theme.highlightedTextColor : Kirigami.Theme.textColor
                    font: Style.styled(Kirigami.Theme.defaultFont, {
                        "italic": row.modelData.preview
                    })
                    Layout.fillWidth: true
                }
            }
        }
    }
}
