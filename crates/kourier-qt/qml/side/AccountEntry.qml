pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.delegates as Delegates
import app.kourier

// One entry of the accounts panel (`AccountsPanel`): "All Chats", an account, "Add Account", or the narrow
// drawer's "Settings". The panel holds what the entries share: the one Tab stop, the choice of shown accounts, the
// account menu.
Delegates.RoundedItemDelegate {
    id: entry

    // The panel this entry belongs to (an `AccountsPanel`).
    required property var panel

    property string label
    property string detail
    property string iconName
    property string avatarName
    property string avatarUrl
    property string badgeIcon
    property string stateName
    property int unreadCount: 0
    // The panel's one Tab stop (`panel.tabEntry`); Up and Down reach the others.
    focusPolicy: entry.panel.tabEntry === entry ? Qt.TabFocus : Qt.NoFocus
    // The key of the action, as the platform writes it (shown in the tooltip).
    property string keys: ""
    // The entry of an account: it has a context menu (`accountMenu`).
    property real menuAccount: 0
    // An account's: whether the list shows its chats, its place among its network's accounts
    // (the number on the badge, 0 = none).
    property bool shownInList: true
    property int badgeNumber: 0
    // A hidden account's picture is faded (its unread pill is not).
    // Only while the choice is offered: with the setting off the panel looks as before (UI-6).
    readonly property bool faded: entry.menuAccount > 0 && entry.panel.choosing && !entry.shownInList
    // The one account still shown while several could be: it cannot be taken out.
    readonly property bool lastShownHere: entry.menuAccount > 0 && entry.panel.choosing && entry.shownInList && App.shownCount === 1
    property string accessibleNote: ""
    // A Shift or Ctrl press is under way or just ended: the click the delegate may still make of
    // it is not "only it" (`modifierClick`).
    property bool modifierPress: false
    function notePress(pressed: bool): void {
        if (pressed) {
            entry.modifierPress = true;
        } else {
            Qt.callLater(() => entry.modifierPress = false);
        }
    }
    // True (once) when the click came from a Shift/Ctrl press the handlers took.
    function modifierClick(): bool {
        const was = entry.modifierPress;
        entry.modifierPress = false;
        return was;
    }

    // Right click, a long press on a touch screen, the Menu key and Shift+F10.
    signal menuRequested(real x, real y)

    // Shift+click and Ctrl+click: one handler each, since `acceptedModifiers` is an exact
    // match (H1). PASSIVE (the default drag threshold): measured in `accounts_shown_ui`, a
    // `ReleaseWithinBounds` handler lost its grab to the delegate's own press (the delegate
    // clicked "only it", the handler was cancelled and never tapped). So the handler taps and
    // the delegate's click that follows is dropped (`modifierClick`).
    TapHandler {
        objectName: "entryShiftTap"
        enabled: entry.menuAccount > 0
        acceptedButtons: Qt.LeftButton
        acceptedModifiers: Qt.ShiftModifier
        onPressedChanged: entry.notePress(pressed)
        onTapped: entry.panel.toggleEntry(entry.menuAccount)
    }
    TapHandler {
        objectName: "entryCtrlTap"
        enabled: entry.menuAccount > 0
        acceptedButtons: Qt.LeftButton
        acceptedModifiers: Qt.ControlModifier
        onPressedChanged: entry.notePress(pressed)
        onTapped: entry.panel.toggleEntry(entry.menuAccount)
    }
    TapHandler {
        enabled: entry.menuAccount > 0
        acceptedButtons: Qt.RightButton
        onTapped: point => entry.menuRequested(point.position.x, point.position.y)
    }
    TapHandler {
        id: entryLongPress
        enabled: entry.menuAccount > 0
        acceptedDevices: PointerDevice.TouchScreen | PointerDevice.Stylus
        onPressedChanged: {
            if (entryLongPress.pressed) {
                entry.panel.menuWanted = true;
            }
        }
        onLongPressed: entry.menuRequested(entryLongPress.point.position.x, entryLongPress.point.position.y)
    }
    Keys.onMenuPressed: entry.menuRequested(-1, -1)
    Keys.onPressed: event => entry.pressKey(event)
    Keys.onReleased: event => entry.releaseKey(event)
    // The keys (a function of their own so a test can hand it a stand-in auto-repeat, which
    // `TestEvent` cannot send). Every repeat of a held key is taken (but Tab and Backtab): a
    // held Space, or the Space of a Ctrl+Space whose Ctrl was let go first, would press and
    // click the entry again and again ("only it", qml.md). Ctrl+Space adds or removes the
    // account; Space (the style's own key click), Return and Enter stay the plain click; Up
    // and Down move to the entry before or after (the panel is one Tab stop).
    function pressKey(event: var): void {
        if (event.isAutoRepeat && event.key !== Qt.Key_Tab && event.key !== Qt.Key_Backtab) {
            event.accepted = true;
            return;
        }
        const plain = (event.modifiers & ~Qt.KeypadModifier) === Qt.NoModifier;
        if (plain && (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)) {
            entry.clicked();
            event.accepted = true;
        } else if (plain && (event.key === Qt.Key_Down || event.key === Qt.Key_Up)) {
            entry.panel.moveFocus(entry, event.key === Qt.Key_Down ? 1 : -1);
            event.accepted = true;
        } else if (entry.menuAccount > 0 && event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier)) {
            entry.menuRequested(-1, -1);
            event.accepted = true;
        } else if (entry.menuAccount > 0 && event.key === Qt.Key_Space && (event.modifiers & Qt.ControlModifier)) {
            entry.panel.toggleEntry(entry.menuAccount);
            event.accepted = true;
        }
    }
    function releaseKey(event: var): void {
        if (event.isAutoRepeat && event.key !== Qt.Key_Tab && event.key !== Qt.Key_Backtab) {
            event.accepted = true;
        }
    }
    Accessible.description: entry.accessibleNote
    // The menu is made before it is first asked for (a menu opened in the moment it
    // was made can come out the size of its padding), but not at the start.
    onHoveredChanged: {
        if (entry.hovered && entry.menuAccount > 0) {
            entry.panel.menuWanted = true;
        }
    }
    onActiveFocusChanged: {
        if (entry.activeFocus && entry.menuAccount > 0) {
            entry.panel.menuWanted = true;
        }
    }

    Layout.fillWidth: true
    // At least the usual height, more when the two lines of text need it.
    implicitHeight: Math.max(Kirigami.Units.gridUnit * 2.8, Math.ceil(entry.implicitContentHeight + entry.topPadding + entry.bottomPadding))
    text: entry.label

    // The active account in a high-contrast scheme: a solid frame as well as the tint,
    // which alone does not set the entry off from the page.
    Rectangle {
        anchors.fill: parent
        visible: Style.highContrast && entry.highlighted
        radius: Kirigami.Units.cornerRadius
        color: "transparent"
        border.width: 2
        border.color: Kirigami.Theme.textColor
    }

    // A tooltip only where the entry has a key to tell (Settings).
    QQC2.ToolTip.visible: entry.keys !== "" && entry.hovered
    QQC2.ToolTip.text: Style.plain(entry.label + " (" + entry.keys + ")")
    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

    contentItem: RowLayout {
        spacing: Kirigami.Units.largeSpacing

        Item {
            implicitWidth: Kirigami.Units.gridUnit * 1.9
            implicitHeight: implicitWidth
            Layout.alignment: Qt.AlignLeft

            Kirigami.Icon {
                anchors.centerIn: parent
                visible: entry.avatarName === ""
                source: entry.iconName
                implicitWidth: Kirigami.Units.iconSizes.smallMedium
                implicitHeight: Kirigami.Units.iconSizes.smallMedium
            }
            Avatar {
                anchors.fill: parent
                visible: entry.avatarName !== ""
                // A hidden account: faded with its badge and dot (plain opacity, as in his
                // mock "1: tint + fade"); the unread pill beside it keeps full strength.
                opacity: entry.faded ? 0.4 : 1
                name: entry.avatarName
                source: entry.avatarUrl
                badge: entry.badgeIcon
                badgeNumber: entry.badgeNumber
                status: entry.stateName
            }
        }

        ColumnLayout {
            spacing: 0
            Layout.fillWidth: true
            QQC2.Label {
                text: entry.label
                textFormat: Text.PlainText
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
            QQC2.Label {
                visible: entry.detail !== ""
                text: entry.detail
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Style.secondary(Kirigami.Theme.textColor, entry.highlighted ? Kirigami.ColorUtils.tintWithAlpha(Kirigami.Theme.backgroundColor, Kirigami.Theme.highlightColor, 0.3) : Kirigami.Theme.backgroundColor)
                font: Kirigami.Theme.smallFont
                Layout.fillWidth: true
            }
        }

        UnreadPill {
            visible: entry.unreadCount > 0
            count: entry.unreadCount
        }

        // The box (where names show, the setting on, two or more accounts): ticked = shown.
        // Not a Tab stop: the entry is (Ctrl+Space). Made only while it shows (a Loader: an
        // entry that can never show one builds nothing, cost M1). The last shown box is
        // greyed; the guard over it keeps its click from the entry (which would close a modal
        // drawer, L8), says why on its own hover (a disabled box gets none) and tells on a
        // click or tap (UI-7).
        Loader {
            active: entry.menuAccount > 0 && entry.panel.choosing
            visible: active

            sourceComponent: Item {
                implicitWidth: entryBox.implicitWidth
                implicitHeight: entryBox.implicitHeight

                QQC2.CheckBox {
                    id: entryBox
                    objectName: "entryBox"
                    anchors.centerIn: parent
                    focusPolicy: Qt.NoFocus
                    checked: entry.shownInList
                    enabled: !entry.lastShownHere
                    Accessible.name: L10n.i18nc("@option:check, %1 an account's name", "Show %1 in the list", entry.label)
                    onToggled: {
                        entry.panel.toggleEntry(entry.menuAccount);
                        entryBox.checked = Qt.binding(() => entry.shownInList);
                    }
                }
                MouseArea {
                    id: entryBoxGuard
                    objectName: "entryBoxGuard"
                    // (Tests read these.)
                    readonly property bool tipShown: entryBoxGuard.enabled && entryBoxGuard.containsMouse
                    readonly property string tipText: entry.panel.lastStaysText
                    anchors.fill: parent
                    enabled: !entryBox.enabled
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton
                    onClicked: entry.panel.tellLastStays()
                    QQC2.ToolTip.visible: entryBoxGuard.tipShown
                    QQC2.ToolTip.text: entryBoxGuard.tipText
                    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                }
            }
        }
    }
}
