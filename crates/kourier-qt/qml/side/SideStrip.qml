pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The strip at the window's edge (wide forms): the views of the side area as checkable tool buttons drawn by
// Breeze (Kate's tool view buttons), Add Account and Settings at the bottom. Exactly one view is checked, none
// while the side area is hidden. A click on an unchecked view shows it, a click on the checked one hides the
// side area (`chosen`; the window decides). It stays when the side area is hidden. No account avatars: the
// Accounts view lists them (his answer, [Q5]).
//
// ONE Tab stop (KDE's sidebar pattern, as the accounts panel): the checked view's button, else the first; Up and
// Down move between the buttons; Space, Return and Enter press the focused one.
Rectangle {
    id: strip

    // The view shown ("chats", "archive", "search", "accounts") and whether the side area is open.
    property string view: "chats"
    property bool shown: true
    // The height of the logo band (the page toolbar's).
    property real headerHeight: Kirigami.Units.gridUnit * 2.5
    // How the platform writes the key that opens the settings (for the tooltip) and the side area's key.
    property string settingsKeys: ""
    property string toggleKeys: ""
    // The strip stands at the window's end edge (L6c): its separator is on the side that faces the side area.
    property bool atRight: false

    signal chosen(string view)
    // The person asked to move the strip and the side area to the logical edge `at` ("left" or "right").
    signal edgeAsked(string at)
    signal addAccountAsked
    signal settingsAsked

    readonly property real stripWidth: Kirigami.Units.gridUnit * 3.5
    readonly property alias buttons: column
    width: strip.stripWidth
    color: Kirigami.Theme.backgroundColor
    Kirigami.Theme.colorSet: Kirigami.Theme.Window
    Kirigami.Theme.inherit: false
    Accessible.role: Accessible.ToolBar
    Accessible.name: L10n.i18nc("@info accessible, the strip of the views of the side area", "Side area views")

    // The view whose button is the one Tab stop: the checked one, else the first.
    readonly property string tabView: strip.shown ? strip.view : "chats"

    // The edge the person SEES the strip at: the logical edge, mirrored in a right-to-left application. The entry names
    // the visual edge it moves to ("Move to Left Edge" while the strip stands at the visual right).
    readonly property bool visualRight: strip.atRight !== strip.LayoutMirroring.enabled
    readonly property alias menu: edgeMenu
    function openMenu(at: Item, x: real, y: real): void {
        edgeMenu.popup(at, x, y);
    }
    function askEdge(): void {
        strip.edgeAsked(strip.atRight ? "left" : "right");
    }
    QQC2.Menu {
        id: edgeMenu
        objectName: "stripMenu"
        QQC2.MenuItem {
            objectName: "stripMoveEdge"
            text: strip.visualRight ? L10n.i18nc("@action:inmenu", "Move to Left Edge") : L10n.i18nc("@action:inmenu", "Move to Right Edge")
            icon.name: strip.visualRight ? "go-previous" : "go-next"
            onTriggered: strip.askEdge()
        }
    }
    // A right click on the strip's empty part.
    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: point => strip.openMenu(strip, point.position.x, point.position.y)
    }

    // The button list in order (tests and the key walk).
    function buttonList(): var {
        const list = [];
        for (let i = 0; i < column.children.length; ++i) {
            const c = column.children[i];
            if (c instanceof QQC2.ToolButton) {
                list.push(c);
            }
        }
        return list;
    }
    function moveFocus(from: Item, step: int): void {
        const list = strip.buttonList();
        const next = list[list.indexOf(from) + step];
        if (next !== undefined) {
            next.forceActiveFocus(Qt.TabFocusReason);
        }
    }
    function viewButton(name: string): Item {
        return strip.buttonList().find(b => b.objectName === "side-" + name) ?? null;
    }

    component StripButton: QQC2.ToolButton {
        id: button

        required property string name
        required property string iconName
        required property string label
        property string keys: ""
        // A view button is checked while its view is shown.
        property bool isView: true

        objectName: "side-" + button.name
        icon.name: button.iconName
        display: QQC2.AbstractButton.IconOnly
        checkable: button.isView
        checked: button.isView && strip.shown && strip.view === button.name
        focusPolicy: button.isView && strip.tabView === button.name ? Qt.TabFocus : Qt.NoFocus
        Layout.alignment: Qt.AlignHCenter
        implicitWidth: Kirigami.Units.gridUnit * 2.5
        implicitHeight: Kirigami.Units.gridUnit * 2.5
        Accessible.name: button.label
        Accessible.description: button.keys
        QQC2.ToolTip.visible: button.hovered
        QQC2.ToolTip.text: Style.plain(button.label + (button.keys !== "" ? " (" + button.keys + ")" : ""))
        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

        // A right click on a view button opens the same menu.
        TapHandler {
            acceptedButtons: Qt.RightButton
            onTapped: point => strip.openMenu(button, point.position.x, point.position.y)
        }

        // A checkable button flips its own mark on a click: the window decides what is checked.
        onToggled: button.checked = Qt.binding(() => button.isView && strip.shown && strip.view === button.name)

        // Every repeat of a held key is taken (but Tab and Backtab): the style clicks a button with the release of
        // Space, and a held key would press again and again (qml.md, "A held key and a button").
        Keys.onPressed: event => button.pressKey(event)
        Keys.onReleased: event => button.releaseKey(event)
        function pressKey(event: var): void {
            if (event.isAutoRepeat && event.key !== Qt.Key_Tab && event.key !== Qt.Key_Backtab) {
                event.accepted = true;
                return;
            }
            const plain = (event.modifiers & ~Qt.KeypadModifier) === Qt.NoModifier;
            if (plain && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
                button.clicked();
                event.accepted = true;
            } else if (plain && event.key === Qt.Key_Menu) {
                strip.openMenu(button, 0, button.height);
                event.accepted = true;
            } else if (plain && (event.key === Qt.Key_Down || event.key === Qt.Key_Up)) {
                strip.moveFocus(button, event.key === Qt.Key_Down ? 1 : -1);
                event.accepted = true;
            }
        }
        function releaseKey(event: var): void {
            if (event.isAutoRepeat && event.key !== Qt.Key_Tab && event.key !== Qt.Key_Backtab) {
                event.accepted = true;
            }
        }
    }

    ColumnLayout {
        id: column
        anchors.fill: parent
        spacing: Kirigami.Units.smallSpacing

        // The logo band, the height of the page toolbar.
        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: strip.headerHeight
            Kirigami.Icon {
                anchors.centerIn: parent
                source: Style.appIcon
                implicitWidth: Kirigami.Units.iconSizes.medium
                implicitHeight: Kirigami.Units.iconSizes.medium
            }
        }

        StripButton {
            name: "chats"
            iconName: Icons.message
            label: L10n.i18nc("@action:button, a view of the side area", "Chats")
            onClicked: strip.chosen("chats")
        }
        StripButton {
            name: "archive"
            iconName: Icons.archive
            label: L10n.i18nc("@action:button, a view of the side area", "Archive")
            onClicked: strip.chosen("archive")
        }
        StripButton {
            name: "search"
            iconName: "edit-find"
            label: L10n.i18nc("@action:button, a view of the side area", "Search")
            onClicked: strip.chosen("search")
        }
        StripButton {
            name: "accounts"
            iconName: "system-users"
            label: L10n.i18nc("@action:button, a view of the side area", "Accounts")
            onClicked: strip.chosen("accounts")
        }

        Item {
            Layout.fillHeight: true
        }

        StripButton {
            name: "add-account"
            isView: false
            iconName: "list-add-user"
            label: L10n.i18nc("@action:button", "Add Account")
            onClicked: strip.addAccountAsked()
        }
        StripButton {
            name: "settings"
            isView: false
            iconName: "configure"
            label: L10n.i18nc("@action:button", "Settings")
            keys: strip.settingsKeys
            onClicked: strip.settingsAsked()
        }
        Item {
            Layout.preferredHeight: Kirigami.Units.smallSpacing
        }
    }

    // The strip's edge against the side area or the pages: one separator for each side (an item whose left and right
    // anchors are switched at run time keeps the width of the moment it had both).
    Kirigami.Separator {
        visible: !strip.atRight
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.right: parent.right
    }
    Kirigami.Separator {
        visible: strip.atRight
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.left: parent.left
    }
}
