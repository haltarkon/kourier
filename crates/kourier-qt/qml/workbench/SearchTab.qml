pragma ComponentBehavior: Bound

import QtQuick
import app.kourier

// The window's ONE Search tab (L8b, design §3: [Q10] "Side area + Open in Tab", [Q11] "Focused group, as preview"). The layout
// (`App.layout.search*`) holds the tab; this object holds what the layout does not: the tab's content (`SearchPanel`, made at
// the first open and kept; `MainWindow.placeSearch` puts it into the group that shows the tab) and the way a hit opens its chat.
// While the tab exists it owns the window's one search; the side area's field filters chats only (`ConversationListPage.tabOwns`).
// Every function is short on purpose (qmllint).
QtObject {
    id: root

    // The window: `fillHost`, the group that shows the tab, the side list page, `openingChat`.
    required property var win
    // The tab's content (null until the first open).
    property SearchPanel panel: null
    // The message a hit opened, whose timeline the keyboard is on its way to (0: none), and its chat.
    property real focusing: 0
    property real focusingChat: 0
    // That chat has been the shown one since the pick (until then another shown chat is the open still on its way).
    property bool focusingSeen: false
    // The narrow form's Back from a chat opened from a hit goes to the Search tab: set by a hit, cleared by any other open.
    property bool backWanted: false

    function ensurePanel(): SearchPanel {
        if (root.panel === null) {
            root.panel = panelComponent.createObject(root.win.contentItem) as SearchPanel;
            root.panel.hitPicked.connect(root.pick);
        }
        return root.panel;
    }

    readonly property Component panelComponent: Component {
        SearchPanel {
            visible: false
        }
    }

    // "Open in Tab": the side area's search (text, chip, `.*`, Match Case) moves into the tab, the side area goes back to Chats
    // with an empty field, and the keyboard is in the tab's field.
    function openFromSide(): void {
        const side = root.win.sideList;
        const text = side.searchField.text;
        const chat = side.searchChat;
        const mine = { "title": side.chipTitle, "avatar": side.chipAvatar, "self": side.chipSelf };
        const regex = side.regexOn;
        const match = side.matchCase;
        const panel = root.ensurePanel();
        App.layout.openSearch(text.trim());
        side.releaseSearch();
        panel.adopt(text, chat, mine.title, mine.avatar, mine.self, regex, match);
        root.win.placePages();
        root.win.showChatsSide();
        root.showInNarrow();
        root.focusLater();
    }

    // The narrow form shows the list or the chat column: the tab is in the column, so it comes to the front.
    function showInNarrow(): void {
        if (!root.win.wideScreen) {
            root.win.showChatColumn();
        }
    }

    // "Search in Tab": what is typed in the side field becomes the tab's search (the tab is shown, the field emptied).
    function searchFromSide(): void {
        const side = root.win.sideList;
        const text = side.searchField.text;
        const panel = root.ensurePanel();
        App.layout.openSearch(text.trim());
        side.searchField.text = "";
        panel.adopt(text, panel.chat, panel.chipTitle, panel.chipAvatar, panel.chipSelf, panel.regexOn, panel.matchCase);
        root.win.placePages();
        root.showInNarrow();
        root.focusLater();
    }

    // The chat's one-chat search (Ctrl+Shift+F, the header's Search) while the tab exists: the chip goes into the tab.
    function searchInChat(): void {
        const panel = root.ensurePanel();
        const t = App.timeline;
        App.layout.openSearch(panel.field.text.trim());
        panel.adopt(panel.field.text, t.conversationId, t.title, t.avatarUrl, t.isSelf, panel.regexOn, panel.matchCase);
        root.win.placePages();
        root.focusLater();
    }

    function focusLater(): void {
        Qt.callLater(root.focusField);
    }

    function focusField(): void {
        if (root.panel !== null && App.layout.searchShown) {
            root.panel.focusField();
        }
    }

    // Back to the tab (Ctrl+Tab, a click on its tab, the narrow form's Back): the keyboard goes to the hit it was on, else to
    // the field.
    function focusBack(): void {
        if (root.panel !== null && App.layout.searchShown && !root.panel.focusCurrent()) {
            root.panel.focusField();
        }
    }

    // The layout has no Search tab any more (any close): the search ends, the side field is not given its query.
    function gone(): void {
        if (root.panel === null) {
            return;
        }
        root.backWanted = false;
        if (root.panel.activeFocus) {
            root.win.contentItem.forceActiveFocus();
        }
        root.panel.reset();
        root.panel.visible = false;
        root.panel.parent = root.win.contentItem;
    }

    // A hit was chosen: its chat opens in the focused group as a preview, at the message, as a hit of the side area does; the
    // tab stays where it is. The keyboard goes to the timeline at the hit once it is there.
    function pick(id: real, message: real): void {
        root.win.pickedHit(id, message);
        root.backWanted = true;
        root.focusing = message;
        root.focusingChat = id;
        root.focusingSeen = false;
        tries.count = 0;
        tries.restart();
    }

    // The hit's chat page takes the keyboard at the message (the rows load a moment after the open). It gives up once
    // the person went elsewhere meanwhile (the Search tab or another chat shown): the keyboard is not taken back from there.
    readonly property Timer tries: Timer {
        property int count: 0

        interval: 50
        repeat: true
        onTriggered: {
            const page = root.win.activeChat;
            const here = App.timeline.conversationId === root.focusingChat;
            root.focusingSeen = root.focusingSeen || here;
            const away = App.layout.searchShown || (root.focusingSeen && !here);
            if (root.focusing === 0 || away || ++count > 60 || (page !== null && page.takeFocus("row", root.focusing))) {
                root.focusing = 0;
                stop();
            }
        }
    }

    // The narrow form's Back from a chat opened from a hit shows the Search tab. True when it did.
    function backToTab(): bool {
        const wanted = root.backWanted && App.layout.hasSearch && root.panel !== null;
        root.backWanted = false;
        if (wanted) {
            App.layout.openSearch(root.panel.field.text.trim());
            Qt.callLater(root.focusBack);
        }
        return wanted;
    }
}
