pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The accounts panel: "All Chats", one entry per account (avatar, network badge, state dot, unread count, the box
// where several accounts can be shown together) and "Add Account". Shown by the narrow window's modal drawer
// (`AccountsDrawer`) and by the side area's Accounts view (`AccountsView`); what they share is here.
//
// Blended chats: which accounts' chats the list shows. A click shows that account alone;
// Shift+click, Ctrl+click, Ctrl+Space, the entry's box and the menu's "Show in List" add or remove it (with the
// setting "Show chats of several accounts together" off they are a click). Shown accounts are tinted ("All Chats"
// when every account is shown), hidden ones faded; at least one account stays shown. The rules live in the view
// model (`ShownAccounts`); this file only asks `App.selectAccount` / `App.toggleAccount`.
ColumnLayout {
    id: accounts

    required property Kirigami.ApplicationWindow window

    // A click on "All Chats" or on an account showed its chats (a modal drawer closes, the side area goes to Chats);
    // "Add Account" was clicked.
    signal picked
    signal addAccount
    // Entries of the owner that join the one Tab stop's walk (the drawer's "Settings"), in order.
    property var trailing: []

    spacing: Kirigami.Units.smallSpacing / 2
    Layout.fillWidth: true
    Layout.topMargin: Kirigami.Units.smallSpacing

    // Two or more accounts: the boxes, the menu's choice items and the shown/hidden words. Late
    // like the drawer's `accountsShown` when it turns false (the box of the leaving account's neighbour must
    // not change the entries' shape in the moment an entry is deleted), at once when it turns true.
    readonly property bool severalNow: accountEntries.count > 1
    property bool severalAccounts: false
    Component.onCompleted: accounts.severalAccounts = accounts.severalNow
    onSeveralNowChanged: {
        if (accounts.severalNow) {
            severalFollow.stop();
            accounts.severalAccounts = true;
        } else {
            severalFollow.restart();
        }
    }
    Timer {
        id: severalFollow
        interval: 300
        onTriggered: accounts.severalAccounts = accounts.severalNow
    }
    // The choice of several accounts is offered: the setting on and two or more accounts. The boxes show with it.
    readonly property bool choosing: App.blend && accounts.severalAccounts
    // Said when the last shown account would be taken out (the greyed box's tooltip, the passive notification of
    // Shift/Ctrl+click, Ctrl+Space and the menu item).
    readonly property string lastStaysText: L10n.i18nc("@info", "At least one account stays in the list")
    // The last shown account was asked to go and stays (tests count it).
    signal lastAccountStays

    // A click on an account: only it.
    function pickAccount(account: real): void {
        App.selectAccount(account);
        accounts.picked();
    }

    // Shift+click, Ctrl+click, Ctrl+Space, the box, "Show in List": the account joins the list or
    // leaves it, the panel stays. With the choice not offered (the setting off, ONE account, or the moment before a
    // second account counts) it is the click: the blend rules start at two accounts (M12, UI-3).
    function toggleEntry(account: real): void {
        if (!accounts.choosing) {
            accounts.pickAccount(account);
            return;
        }
        if (!App.toggleAccount(account)) {
            accounts.tellLastStays();
        }
    }

    // The last shown account stays: said by a passive notification (Shift/Ctrl+click,
    // Ctrl+Space, "Show in List", a click or tap on its greyed box).
    function tellLastStays(): void {
        accounts.lastAccountStays();
        accounts.window.showPassiveNotification(accounts.lastStaysText, "short");
    }

    // The keyboard (KDE's sidebar pattern, UI-4): the panel is ONE Tab stop, the entry the list
    // follows (the first tinted one: "All Chats" when every account is shown), else "All Chats";
    // Up and Down move between the entries ("All Chats", the accounts, "Add Account", the owner's);
    // Return, Enter and Space click the focused entry.
    readonly property Item tabEntry: {
        if (allChatsEntry.highlighted) {
            return allChatsEntry;
        }
        for (let i = 0; i < accountEntries.count; i++) {
            const e = accountEntries.itemAt(i) as AccountEntry;
            if (e !== null && e.highlighted) {
                return e;
            }
        }
        return allChatsEntry;
    }
    function entryList(): var {
        const list = [allChatsEntry];
        for (let i = 0; i < accountEntries.count; i++) {
            const e = accountEntries.itemAt(i);
            if (e !== null) {
                list.push(e);
            }
        }
        list.push(addAccountEntry);
        return list.concat(accounts.trailing);
    }
    function moveFocus(from: Item, step: int): void {
        const list = accounts.entryList();
        const next = list[list.indexOf(from) + step];
        if (next !== undefined && next.visible) {
            next.forceActiveFocus(Qt.TabFocusReason);
        }
    }

    // The account entry at `index` of the panel, and "All Chats" (tests).
    function accountEntry(index: int): Item {
        return accountEntries.itemAt(index);
    }
    function allChats(): Item {
        return allChatsEntry;
    }

    // The dialog of an account's chat list tag, made when first asked for.
    property AccountTagDialog tagDialogItem: null
    function tagDialog(): AccountTagDialog {
        if (accounts.tagDialogItem === null) {
            accounts.tagDialogItem = tagDialogComponent.createObject(accounts) as AccountTagDialog;
        }
        return accounts.tagDialogItem;
    }
    Component {
        id: tagDialogComponent
        AccountTagDialog {}
    }

    // The context menu of an account's entry (link feedback L4): what Settings → "Accounts"
    // offers for it. Made once an account entry is hovered, focused or pressed.
    property bool menuWanted: false
    property QQC2.Menu accountMenu: null
    onMenuWantedChanged: {
        if (accounts.menuWanted && accounts.accountMenu === null) {
            accounts.accountMenu = accountMenuComponent.createObject(accounts) as QQC2.Menu;
        }
    }
    // (A Component, not a Loader: an Item here would go into the panel's layout.)
    Component {
        id: accountMenuComponent

        QQC2.Menu {
            id: accountMenu

            // One color of the account's chats ("": its network's).
            component ColorItem: QQC2.MenuItem {
                property string value

                icon.source: value === "" ? "" : "image://kourierart/swatch/" + value.slice(1)
                icon.color: "transparent"
                checkable: true
                checked: (accountMenu.actions.ownTint ?? "") === value
                onTriggered: {
                    App.setAccountTint(accountMenu.account, value);
                    checked = Qt.binding(() => (accountMenu.actions.ownTint ?? "") === value);
                }
            }

            // The account the menu was opened for, and what it offers
            // (`App.accountActions`).
            property real account: 0
            property string accountName: ""
            // Its own number or ID on its network ("": not known).
            property string accountNumber: ""
            property var actions: ({})
            // Set at popup (M6): whether the account is shown, and whether the choice items show.
            property bool listed: false
            property bool choosing: false

            popupType: QQC2.Popup.Item

            // A checkable item flips its own `checked` when triggered, which would break a
            // binding: it is set each time the menu opens.
            onAboutToShow: showInList.checked = accountMenu.listed

            QQC2.MenuItem {
                id: showInList
                objectName: "drawer-show-in-list"
                visible: accountMenu.choosing
                enabled: visible
                height: visible ? implicitHeight : 0
                checkable: true
                text: L10n.i18nc("@action:inmenu", "Show in List")
                onTriggered: accounts.toggleEntry(accountMenu.account)
            }
            QQC2.MenuItem {
                objectName: "drawer-show-only"
                visible: accountMenu.choosing
                enabled: visible
                height: visible ? implicitHeight : 0
                text: L10n.i18nc("@action:inmenu", "Show Only This Account")
                onTriggered: accounts.pickAccount(accountMenu.account)
            }
            QQC2.MenuSeparator {
                visible: accountMenu.choosing
                height: visible ? implicitHeight : 0
            }

            QQC2.Menu {
                objectName: "drawer-account-color"
                popupType: QQC2.Popup.Item
                title: L10n.i18nc("@title:menu the color of an account's chats", "Color")

                ColorItem {
                    text: L10n.i18nc("@item:inmenu account color: the one of its network", "Network Color")
                }
                QQC2.MenuSeparator {}
                ColorItem {
                    value: "#3a76f0"
                    text: L10n.i18nc("@item:inmenu account color", "Blue")
                }
                ColorItem {
                    value: "#1da851"
                    text: L10n.i18nc("@item:inmenu account color", "Green")
                }
                ColorItem {
                    value: "#14a3a3"
                    text: L10n.i18nc("@item:inmenu account color", "Teal")
                }
                ColorItem {
                    value: "#8b5cf6"
                    text: L10n.i18nc("@item:inmenu account color", "Violet")
                }
                ColorItem {
                    value: "#e0529c"
                    text: L10n.i18nc("@item:inmenu account color", "Pink")
                }
                ColorItem {
                    value: "#dc4c3e"
                    text: L10n.i18nc("@item:inmenu account color", "Red")
                }
                ColorItem {
                    value: "#ef8a17"
                    text: L10n.i18nc("@item:inmenu account color", "Orange")
                }
                ColorItem {
                    value: "#d9b310"
                    text: L10n.i18nc("@item:inmenu account color", "Yellow")
                }
                ColorItem {
                    value: "#7f8c8d"
                    text: L10n.i18nc("@item:inmenu account color", "Gray")
                }
                ColorItem {
                    value: "#0b1215"
                    text: L10n.i18nc("@item:inmenu account color", "Dark")
                }
            }

            QQC2.MenuItem {
                objectName: "drawer-account-tag"
                icon.name: "tag"
                text: L10n.i18nc("@action:inmenu", "Chat List Tag…")
                onTriggered: accounts.tagDialog().openFor(accountMenu.account, accountMenu.actions.ownTag ?? "")
            }
            QQC2.MenuItem {
                objectName: "drawer-copy-name"
                visible: accountMenu.accountName !== ""
                enabled: visible
                height: visible ? implicitHeight : 0
                icon.name: "edit-copy"
                text: L10n.i18nc("@action:inmenu", "Copy Name")
                onTriggered: App.copyShown(accountMenu.accountName)
            }
            QQC2.MenuItem {
                objectName: "drawer-copy-number"
                visible: accountMenu.accountNumber !== ""
                enabled: visible
                height: visible ? implicitHeight : 0
                icon.name: "edit-copy"
                text: L10n.i18nc("@action:inmenu", "Copy Number or ID")
                onTriggered: App.copyShown(accountMenu.accountNumber)
            }
            QQC2.MenuItem {
                objectName: "drawer-copy-link"
                icon.name: "edit-copy"
                text: L10n.i18nc("@action:inmenu", "Copy Link")
                onTriggered: App.copyAccount("link", accountMenu.account)
            }

            // (A hidden item is disabled too: the menu's keyboard navigation does not skip an
            // item that is only invisible, and "Transfer History from Phone…" must not be
            // reachable with Down and Return while an import runs.)
            QQC2.MenuItem {
                visible: accountMenu.actions.transfer === true
                enabled: visible
                height: visible ? implicitHeight : 0
                icon.name: "document-import"
                text: accountMenu.actions.transferLabel ?? ""
                onTriggered: App.askReplace(accountMenu.account)
            }
            QQC2.MenuItem {
                visible: accountMenu.actions.unlink === true
                enabled: visible
                height: visible ? implicitHeight : 0
                icon.name: "network-disconnect"
                text: accountMenu.actions.unlinkLabel ?? ""
                onTriggered: App.askAccountAction(accountMenu.account, "unlink")
            }
            QQC2.MenuItem {
                objectName: "drawer-remove-account"
                icon.name: "list-remove-user"
                text: accountMenu.actions.removeLabel ?? ""
                onTriggered: App.askAccountAction(accountMenu.account, "remove")
            }
        }
    }

    // Opens the menu of `account` at (`x`, `y`) of `entry`, or under the entry (keyboard). A
    // menu that does not exist yet (the pointer never hovered an entry, nothing was focused or
    // pressed) is made now and shown in the next turn of the event loop: a menu popped up in
    // the moment it was made can come out the size of its padding and never open.
    function openAccountMenu(entry: Item, account: real, x: real, y: real): void {
        const actions = App.accountActions.find(a => a.account === account);
        if (actions === undefined) {
            return;
        }
        const existed = accounts.accountMenu !== null;
        accounts.menuWanted = true;
        if (accounts.accountMenu === null) {
            return;
        }
        if (existed) {
            accounts.popupAccountMenu(entry, account, x, y);
        } else {
            Qt.callLater(accounts.popupAccountMenu, entry, account, x, y);
        }
    }

    function popupAccountMenu(entry: Item, account: real, x: real, y: real): void {
        const actions = App.accountActions.find(a => a.account === account);
        const menu = accounts.accountMenu;
        if (actions === undefined || menu === null || entry === null) {
            return;
        }
        menu.account = account;
        menu.accountName = entry.name ?? "";
        menu.accountNumber = entry.number ?? "";
        menu.actions = actions;
        menu.listed = actions.shown === true;
        menu.choosing = accounts.choosing;
        if (x < 0) {
            menu.popup(entry, 0, entry.height);
        } else {
            menu.popup(entry, x, y);
        }
    }

    AccountEntry {
        id: allChatsEntry
        panel: accounts
        label: L10n.i18nc("@action:button all conversations", "All Chats")
        iconName: Icons.message
        // Tinted when every account is shown (with one account: as before, M12).
        highlighted: App.currentAccount < 0 && App.allShown
        onClicked: {
            App.selectAccount(-1);
            accounts.picked();
        }
    }

    Kirigami.Separator {
        Layout.fillWidth: true
        Layout.leftMargin: Kirigami.Units.largeSpacing
        Layout.rightMargin: Kirigami.Units.largeSpacing
    }

    // The accounts sit in a Column of their own, never straight in this layout. A Qt
    // Quick Layout keeps a removed child in its engine until its next polish, and the
    // Repeater deletes the entry before that (a window that is hidden in the tray never
    // polishes): the next size read of the panel, Kirigami's `Layout.minimumHeight` of
    // its main column, then walks the freed entry (a use-after-free that crashed the
    // application, `account_actions_ui` case `trayed`). A positioner drops a removed
    // child at once. Nothing that the Repeater makes or deletes may be a direct child
    // of a layout here.
    Column {
        visible: accountEntries.count > 0
        spacing: Kirigami.Units.smallSpacing / 2
        Layout.fillWidth: true

        Repeater {
            id: accountEntries
            model: App.accounts
            delegate: AccountEntry {
                // (The Column does not stretch its children: the entry's own
                // `Layout.fillWidth` does nothing in it.)
                width: parent ? parent.width : 0
                panel: accounts
                required property real accountId
                required property string name
                // The model's avatar fills the entry's own property.
                required avatarUrl
                required property string networkName
                required property string networkIcon
                required property string status
                required property string statusLabel
                required property int unread
                // The account's own number or address on its network (empty when unknown).
                required property string number
                // Which device of its identity it is, when another account looks the same
                // (two links of one identity from an older profile); empty otherwise.
                required property string device
                required property bool shown
                required property int place

                label: name
                // Which account it is: its number where the network has one (the badge on
                // the picture says which network), then its state.
                detail: (number !== "" ? number : networkName) + (device !== "" ? " · " + device : "") + " · " + statusLabel
                avatarName: name
                badgeIcon: networkIcon
                stateName: status
                unreadCount: unread
                shownInList: shown
                badgeNumber: place
                // The account shown alone (a click), or one of several shown.
                highlighted: App.currentAccount === accountId || (shown && !App.allShown)
                menuAccount: accountId
                accessibleNote: !accounts.choosing ? "" : (shown ? L10n.i18nc("@info accessible", "Shown in the list. Ctrl+Space shows or hides it.") : L10n.i18nc("@info accessible", "Hidden from the list. Ctrl+Space shows or hides it."))
                onMenuRequested: (x, y) => accounts.openAccountMenu(this, accountId, x, y)
                onClicked: {
                    if (!modifierClick()) {
                        accounts.pickAccount(accountId);
                    }
                }
            }
        }
    }

    AccountEntry {
        id: addAccountEntry
        panel: accounts
        label: L10n.i18nc("@action:button", "Add Account")
        iconName: "list-add"
        onClicked: accounts.addAccount()
    }
}
