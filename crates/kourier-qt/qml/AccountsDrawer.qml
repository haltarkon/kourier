pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The narrow window's modal drawer: the accounts panel (`AccountsPanel`) and "Settings". The wide forms have no
// drawer: the strip at the window's edge and the side area's Accounts view (`side/`) take its place (L6b), and this
// drawer is disabled there. Kirigami's GlobalDrawer cannot be the strip: a collapsed one that is not modal pushes the
// window's content from the LEFT only (`ApplicationWindow`'s `contentItem.anchors.leftMargin`), whatever its `edge`,
// and L6c puts the strip at the right edge.
Kirigami.GlobalDrawer {
    id: drawer

    required property Kirigami.ApplicationWindow window

    signal openSettings
    signal addAccount

    // How the platform writes the key that opens the settings (for the entry's tooltip).
    property string settingsKeys: ""

    // Whether the window acts as one that has accounts: `App.hasAccounts`, but a moment
    // LATE when it turns false. The last account leaving changes the page behind the
    // drawer (the welcome page replaces the list); a drawer or strip that turned into a
    // disabled one in that same moment would change its shape under it. A UI choice,
    // no guard against a crash: the account entries sit in a Column of the panel, so that the
    // delay does not decide whether a layout still names a freed entry (it once did: the
    // flip in the moment of the deletion, `transfer_review_ui` case `wide-many`, and the
    // same read in a window hidden in the tray, `account_actions_ui` case `trayed`).
    // MainWindow's `enabled` and the strip follow this too. An account arriving is followed at once.
    // It is set once when the drawer is made and then only by the handler below, never a
    // binding to `App.hasAccounts` (`link_actions_ui` case `drawer` holds that: a drawer
    // made while the accounts are already there follows the last one's leaving late too).
    property bool accountsShown: false
    Component.onCompleted: drawer.accountsShown = App.hasAccounts
    Connections {
        target: App
        function onHasAccountsChanged(): void {
            if (App.hasAccounts) {
                accountsFollow.stop();
                drawer.accountsShown = true;
            } else {
                accountsFollow.restart();
            }
        }
    }
    Timer {
        id: accountsFollow
        interval: 300
        onTriggered: drawer.accountsShown = App.hasAccounts
    }

    // What the panel inside says (tests read them here).
    readonly property alias panel: panel
    readonly property bool choosing: panel.choosing
    readonly property string lastStaysText: panel.lastStaysText
    readonly property Item tabEntry: panel.tabEntry
    property alias accountMenu: panel.accountMenu
    property alias menuWanted: panel.menuWanted
    signal lastAccountStays
    Connections {
        target: panel
        function onLastAccountStays(): void {
            drawer.lastAccountStays();
        }
    }
    function entryList(): var {
        return panel.entryList();
    }
    function accountEntry(index: int): Item {
        return panel.accountEntry(index);
    }
    function allChats(): Item {
        return panel.allChats();
    }
    function openAccountMenu(entry: Item, account: real, x: real, y: real): void {
        panel.openAccountMenu(entry, account, x, y);
    }

    // The narrow window's count of unread messages in hidden accounts sits on the closed menu
    // button, drawn by the list page's title (`ConversationListPage` `chatsHeading`, UI-1); the
    // handle's tooltip says it too.
    handleClosedToolTip: App.hiddenUnread > 0 ? L10n.i18ncp("@info:tooltip, %1 how many", "Open the side panel · %1 unread message in hidden accounts", "Open the side panel · %1 unread messages in hidden accounts", App.hiddenUnread) : L10n.i18nc("@info:tooltip", "Open the side panel")
    handleOpenToolTip: L10n.i18nc("@info:tooltip", "Close the side panel")

    // Modal and a plain drawer button: only where the window is narrow. A wide window has the strip.
    modal: true
    collapsible: false
    collapsed: false
    collapseButtonVisible: false
    enabled: !drawer.window.wideScreen && drawer.accountsShown
    onEnabledChanged: {
        if (!drawer.enabled) {
            drawer.close();
        }
    }
    width: Kirigami.Units.gridUnit * 17
    leftPadding: 0
    rightPadding: 0
    topPadding: 0
    bottomPadding: 0

    header: Kirigami.AbstractApplicationHeader {
        contentItem: RowLayout {
            spacing: Kirigami.Units.smallSpacing
            anchors.fill: parent
            anchors.leftMargin: Kirigami.Units.largeSpacing
            Kirigami.Icon {
                source: Style.appIcon
                implicitWidth: Kirigami.Units.iconSizes.medium
                implicitHeight: Kirigami.Units.iconSizes.medium
            }
            Kirigami.Heading {
                level: 3
                text: "Kourier"
                Layout.fillWidth: true
            }
        }
    }

    topContent: AccountsPanel {
        id: panel
        window: drawer.window
        trailing: [settingsEntry]
        // A click on an account closes the modal drawer; so does "Add Account".
        onPicked: drawer.close()
        onAddAccount: {
            drawer.addAccount();
            drawer.close();
        }
    }

    footer: ColumnLayout {
        spacing: 0
        Kirigami.Separator {
            Layout.fillWidth: true
        }
        AccountEntry {
            id: settingsEntry
            panel: panel
            Layout.margins: Kirigami.Units.smallSpacing
            label: L10n.i18nc("@action:button", "Settings")
            keys: drawer.settingsKeys
            iconName: "configure"
            onClicked: {
                drawer.openSettings();
                drawer.close();
            }
        }
    }
}
