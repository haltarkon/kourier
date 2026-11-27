pragma ComponentBehavior: Bound

import QtQuick
import app.kourier

// The window's ONE details page (L7b, design §4: [Q4] "In the same group", [Q6] "One at a time"): a person's or a group's
// page as a tab. The layout (`App.layout.details*`) holds the tab; this object holds what the layout does not: the
// window's one `DetailsPanel` (made at the first open, then kept and moved into the page area of the group that shows
// the tab: `MainWindow.placeDetails`), the chat page that opened it and what it clicked (where the keyboard goes back
// to), and the subject the panel was started for. Every function is short on purpose (qmllint).
QtObject {
    id: root

    // Where the panel is made before a group takes it.
    required property Item parentItem
    // The window's one panel (null until the first open).
    property DetailsPanel panel: null
    // The chat that asked for the tab (0: none) and what was clicked there: "" (the header), "composer" (a sender or a
    // mention), "row" (the message menu of a row). The PAGE is found when the keyboard goes back (`pageOf`): the chat may
    // have been moved to another group since, and the group it stood in may be gone.
    property real openerChat: 0
    property string opener: ""
    // The message the menu was about when the opener is "row".
    property real openerMessage: 0
    // The chat page that shows chat `conv` now (a function the window gives), or null.
    property var pageOf: null
    // Whether a popup holds the keyboard (a function the window gives): the keyboard is not taken from it.
    property var popupHasKeyboard: null
    // The subject the panel was started for ("p:<account>:<user>", "g:<conv>"; "" for none).
    property string prepared: ""
    // An open is under way: the group views changing meanwhile do not start the panel themselves.
    property bool opening: false
    // The keyboard goes back to the opener when the tab goes (not when its subject ended).
    property bool keepFocus: true
    // The tab is being closed on purpose (the X, Back, Escape): only then does the keyboard go back to the opener. A tab that
    // another chat's open replaced leaves the keyboard where that open put it.
    property bool explicit: false

    // The keyboard is on its way back to an opener (`returnFocus`).
    property var focusing: null
    readonly property Timer focusTimer: Timer {
        property int tries: 0

        interval: 30
        repeat: true
        onTriggered: {
            const page = root.focusing !== null && root.pageOf !== null ? root.pageOf(root.focusing.chat) as ChatPage : null;
            // (Not once a page has opened again: the keyboard is the page's then.)
            if (page !== null && ++tries <= 3 && !App.layout.hasDetails && !(root.popupHasKeyboard?.() ?? false)) {
                page.takeFocus(root.focusing.opener, root.focusing.message);
            } else {
                root.focusing = null;
                stop();
            }
        }
    }

    // The panel has to be put into the group that shows the tab (or hidden).
    signal placeAsked
    // A chat the panel offers (a group in common, Message) is to be opened.
    signal chatRequested(real id)
    signal customTimerRequested(real conversation, int min, int max, int step, int current)
    // No chat page took the keyboard back: the window gives it to the shown chat.
    signal focusAsked

    // The subject the layout's details tab shows.
    function subjectKey(): string {
        const l = App.layout;
        if (l.detailsKind === "person") {
            return "p:" + l.detailsAccount + ":" + l.detailsUser;
        }
        return l.detailsKind === "group" ? "g:" + l.detailsConv : "";
    }

    // The bottom level of the tab.
    function bottomLevel(): string {
        return App.layout.detailsKind === "group" ? "group" : "person";
    }

    function ensurePanel(): DetailsPanel {
        if (root.panel === null) {
            root.panel = panelComponent.createObject(root.parentItem, {
                "chatModel": App.timeline
            }) as DetailsPanel;
            root.panel.visible = false;
        }
        return root.panel;
    }

    // A request from `page`'s chat: the header's button (`user` empty) or a sender or a mention (`user`).
    function open(page: ChatPage, user: string): void {
        root.focusing = null;
        focusTimer.stop();
        // What opened it is read before the layout moves anything: the message menu and its row go with the chat's pane.
        const menu = page.timeline.messageMenu.visible;
        const message = menu ? (TimelineActions.activeMessage || (page.timeline.rowList.currentItem?.messageId ?? 0)) : 0;
        root.opening = true;
        const mode = App.layout.openDetailsOfChat(user);
        root.opening = false;
        if (mode === "") {
            return;
        }
        root.ensurePanel();
        if (mode === "stack") {
            root.stack(user);
        } else {
            root.begin(user, menu, message);
        }
    }

    // The page stacks on the tab that stands beside its chat (P3's rule: Back returns to the level below as it was).
    function stack(user: string): void {
        if (root.panel.levels.length === 1 && root.panel.level === "person") {
            // (A person's page below a person: the tab shows the new person.)
            root.opening = true;
            App.layout.retargetDetails(user);
            root.opening = false;
            root.prepared = root.subjectKey();
        }
        root.panel.pushPerson();
    }

    // A new tab opened (the layout opened it): the panel starts at its bottom level and takes its place.
    function begin(user: string, menu: bool, message: real): void {
        root.focusing = null;
        focusTimer.stop();
        const panel = root.panel;
        panel.reset();
        panel.start(root.bottomLevel());
        if (root.bottomLevel() === "person") {
            App.closeGroup();
        } else {
            App.closePerson();
        }
        root.openerChat = App.layout.detailsOrigin;
        root.opener = user === "" ? "" : (menu ? "row" : "composer");
        root.openerMessage = root.opener === "row" ? message : 0;
        const opened = root.pageOf(root.openerChat) as ChatPage;
        if (opened !== null) {
            opened.timeline.keepCurrent = root.opener === "row";
        }
        root.keepFocus = true;
        root.prepared = root.subjectKey();
        root.placeAsked();
        panel.forceActiveFocus();
    }

    // The tab is shown for a subject the panel was not started for (a restart, a tab shown again after another
    // subject): its page is asked for again and the panel starts at the bottom level.
    function prepare(): void {
        const key = root.subjectKey();
        if (root.opening || key === "" || key === root.prepared) {
            return;
        }
        const panel = root.ensurePanel();
        panel.reset();
        root.prepared = key;
        root.openerChat = 0;
        root.opener = "";
        if (App.layout.askDetailsPage()) {
            panel.start(root.bottomLevel());
        }
    }

    // The X: the tab closes and the keyboard goes back to the opener.
    function close(returnFocus: bool): void {
        root.keepFocus = returnFocus;
        root.explicit = true;
        App.layout.closeDetails();
        root.explicit = false;
    }

    // Back (the toolbar's arrow, Alt+Left): one level back; at the bottom level the origin chat's tab is shown.
    function goBack(): bool {
        if (root.panel === null) {
            return false;
        }
        if (!root.panel.back()) {
            root.leave();
        }
        return true;
    }

    // At the bottom level: the origin chat's tab is shown and a preview tab closes (the layout decides); without an
    // origin tab the tab closes.
    function leave(): void {
        root.keepFocus = true;
        root.explicit = true;
        App.layout.detailsBack();
        root.explicit = false;
        // (A tab that stays as a tab is still there: the keyboard goes back by hand; a closed one did it in `gone`.)
        if (App.layout.hasDetails) {
            root.returnFocus();
        }
    }

    // The layout has no details tab any more (closed, replaced by a chat's preview, its subject went): nothing of
    // the page stays on screen or is asked about.
    function gone(): void {
        root.prepared = "";
        if (root.panel === null) {
            return;
        }
        root.panel.reset();
        root.panel.visible = false;
        App.closePerson();
        App.closeGroup();
        // (The gallery slots of the pages and of the level of all media: nothing is asked about once no page is on screen.)
        App.closeChatMedia("all");
        if (root.explicit) {
            root.returnFocus();
        } else {
            root.forgetOpener();
        }
    }

    // The tab was replaced by another chat's open: the opener's row is not kept current any more and the keyboard goes to the
    // chat that is shown now.
    function forgetOpener(): void {
        const page = root.openerChat !== 0 && root.pageOf !== null ? root.pageOf(root.openerChat) as ChatPage : null;
        if (page !== null) {
            page.timeline.keepCurrent = false;
        }
        root.openerChat = 0;
        root.opener = "";
        root.openerMessage = 0;
        Qt.callLater(root.focusAsked);
    }

    // The keyboard goes back to what opened the tab (the row of the message menu, the composer, the header's button),
    // else to the shown chat.
    function returnFocus(): void {
        const page = root.openerChat !== 0 && root.pageOf !== null ? root.pageOf(root.openerChat) as ChatPage : null;
        const opener = root.opener;
        const message = root.openerMessage;
        root.openerChat = 0;
        root.opener = "";
        if (page === null) {
            root.focusAsked();
            return;
        }
        page.timeline.keepCurrent = false;
        if (root.keepFocus) {
            // At once when the opener has what it takes, and again for the next 100 ms: the header of a chat that just came
            // back comes a moment later, and the group that became the focused one asks for the composer's keyboard.
            if (!(root.popupHasKeyboard?.() ?? false)) {
                page.takeFocus(opener, message);
            }
            root.focusing = { "chat": page.chatModel.conversationId, "opener": opener, "message": message };
            focusTimer.tries = 0;
            focusTimer.start();
        } else if (opener === "row") {
            page.timeline.rowList.dropCurrent();
        }
    }

    readonly property Component panelComponent: Component {
        DetailsPanel {
            originChat: App.layout.detailsOrigin
            onCloseRequested: root.close(true)
            onBackAtBottom: root.leave()
            onChatRequested: id => root.chatRequested(id)
            onCustomTimerRequested: (conversation, min, max, step, current) => root.customTimerRequested(conversation, min, max, step, current)
        }
    }

    // The subject went (the person left, the group ended): the tab closes and the keyboard stays where it is. One turn
    // later: both signals come from inside the App's drain of the source's answers, which still holds the source, and a
    // layout operation needs it.
    readonly property Connections ended: Connections {
        target: App
        function onPersonEnded(): void {
            Qt.callLater(() => root.close(false));
        }
        function onGroupEnded(): void {
            Qt.callLater(() => root.close(false));
        }
    }
}
