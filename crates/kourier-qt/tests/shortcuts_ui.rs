//! The window's keyboard shortcuts and the keyboard's way through the window (KDE HIG pass,
//! architecture §14.2 item 4), with real key events on the app's own main window over the
//! real core on the fake network (offscreen, `harness = false`; the events come from Qt's
//! `TestEvent`, delivered to the window like the platform's):
//!
//! - Ctrl+K (and the platform's Find, Ctrl+F) puts the keyboard in the conversation list's
//!   search field; Enter there opens the first chat that matches and the composer takes the
//!   keyboard (the quick switch);
//! - Alt+Down opens the next chat of the list, Alt+Up the one above (the ends do not wrap), also
//!   while the composer has the keyboard; Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+PgDn and Ctrl+PgUp are the
//!   workbench's tab keys (L6a) and change nothing with one tab in the group;
//! - a dialog has the keyboard to itself: the chat keys do nothing while one is open;
//! - Ctrl+, opens the settings; Ctrl+Q asks the application to quit (`closedForGood`);
//! - the tab order of the window is the search field, the conversations, the way into the
//!   archive (the list's last row, while there are archived chats), the timeline and the
//!   composer;
//! - a row of the conversation list has a menu (the Menu key and Shift+F10 on the current row,
//!   a right click) with "Mark as Read" only for a chat with unread messages (and, on an account
//!   whose network writes the settings, Mark as Unread, Pin, Mute and Archive, A10d); the entry,
//!   chosen by the keyboard, clears that chat's unread count without opening the chat and
//!   leaves the other chats alone;
//! - every button and every text field that is on screen has an accessible name (its text, or
//!   `Accessible.name`).
//!
//! A second run of the same binary under the KDE platform theme presses the keys whose standard form the theme
//! defines (find, the settings, close, quit): there a key can end up listed twice in one `Shortcut`.

mod support;

use cxx_qt_lib::{QByteArray, QGuiApplication, QQmlApplicationEngine, QUrl};
use kourier_app::{App, FixtureOptions, Launch, StartOptions};
use kourier_qt::{UiContext, UiOptions};

const SCRIPT: &str = r##"
import QtQuick
import QtQml
import app.kourier

// The app's own main window is the root (wide: the list and the chat side by side).
MainWindow {
    id: win

    width: 1100
    height: 760
    visible: true

    property string step: "start"
    property int waits: 0
    property var ev: null
    property bool quitSeen: false
    property var kdeModal: null
    // The second run, under the KDE platform theme.
    readonly property bool kdeRun: KDE_RUN
    // The theme's own Quit key: empty without a platform theme, where the KDE run would prove nothing.
    Shortcut { id: themeQuit; sequences: [StandardKey.Quit]; enabled: false }
    property real first: 0
    property real second: 0
    // The open chat before a letter was typed into the search field, and when it was typed.
    property real before: 0
    property real typedAt: 0
    property int rowOpened: 0
    // The list rows of the "Mark as Read" steps: one with news, one without, the open chat
    // before, the news chat's id and the other chats that have news.
    property int menuUnread: -1
    property int menuRead: -1
    property real openBefore: 0
    property real unreadId: 0
    property var otherUnread: []

    onClosedForGood: win.quitSeen = true

    function fail(msg: string): void {
        console.error("FAIL [" + step + "]: " + msg);
        Qt.exit(1);
    }

    function later(what: string): void {
        win.waits += 1;
        if (win.waits > 1500) {
            fail("never happened: " + what);
        }
    }

    function next(step: string): void {
        win.step = step;
        win.waits = 0;
    }

    function key(k: int, modifiers: int): void {
        if (!win.ev.keyClick(k, modifiers, -1)) {
            win.fail("the key event was not delivered");
        }
    }

    // The first item below `root` that `pred` accepts.
    function find(root: Item, pred: var): Item {
        if (pred(root)) {
            return root;
        }
        for (const child of root.children) {
            const hit = win.find(child, pred);
            if (hit) {
                return hit;
            }
        }
        return null;
    }

    function searchField(): Item {
        return win.find(win.pageStack.get(0), i => i.placeholderText === "Search" && i.selectAll !== undefined);
    }

    // The staged forward's card (its Look combo holds a text field of its own) is no text area.
    function inForwardCard(item: Item): bool {
        const card = win.chatPage.composer.forwardCard;
        for (let c = item; c; c = c.parent) {
            if (c === card) {
                return true;
            }
        }
        return false;
    }

    function composerField(): Item {
        return win.chatPage ? win.find(win.chatPage.composer, i => i.placeholderText !== undefined && i.cursorPosition !== undefined && !win.inForwardCard(i)) : null;
    }

    // Buttons and text fields on screen that a screen reader would meet without a name.
    function unnamed(root: Item): var {
        const bad = [];
        const walk = item => {
            if (!item.visible || !item.enabled || item.width <= 0 || item.height <= 0) {
                return;
            }
            const button = item.pressed !== undefined && item.text !== undefined && item.checkable !== undefined;
            const field = item.placeholderText !== undefined && item.cursorPosition !== undefined;
            if (button && item.text === "" && item.Accessible.name === "") {
                bad.push("button " + item);
            } else if (field && item.Accessible.name === "") {
                bad.push("field " + item + " (" + item.placeholderText + ")");
            }
            for (const child of item.children) {
                walk(child);
            }
        };
        walk(root);
        return bad;
    }

    property bool busy: false
    Timer {
        interval: 40
        repeat: true
        running: true
        onTriggered: {
            if (win.busy) {
                return;
            }
            win.busy = true;
            try {
                win.tick();
            } finally {
                win.busy = false;
            }
        }
    }

    function tick(): void {
        switch (win.step) {
        case "start":
            if (!win.started || !App.hasAccounts || App.conversationAt(1) === 0) return win.later("the list");
            win.ev = Qt.createQmlObject("import QtTest\nTestEvent {}", win.contentItem, "shortcuts_ui_events.qml");
            win.first = App.conversationAt(0);
            win.second = App.conversationAt(1);
            win.next(win.kdeRun ? "kde-keys" : "find");
            return;
        // The KDE platform theme makes the standard keys real (Quit is Ctrl+Q, Find Ctrl+F, Preferences Ctrl+Shift+,), so
        // a Shortcut that lists a literal beside its standard key may hold one key twice. Qt calls that ambiguous, and
        // `onActivated` alone never hears it.
        case "kde-keys": {
            if (themeQuit.nativeText === "") return win.fail("no KDE platform theme: this run proves nothing");
            const search = win.searchField();
            if (!search) return win.later("the search field");
            for (const k of [Qt.Key_K, Qt.Key_F]) {
                win.contentItem.forceActiveFocus();
                win.key(k, Qt.ControlModifier);
                if (!search.activeFocus) return win.fail((k === Qt.Key_K ? "Ctrl+K" : "Ctrl+F") + " does not focus the search field");
            }
            win.contentItem.forceActiveFocus();
            win.key(Qt.Key_Comma, Qt.ControlModifier);
            win.next("kde-settings");
            return;
        }
        case "kde-settings":
            if (!win.settingsOpen) return win.later("Ctrl+, opens the settings");
            win.key(Qt.Key_W, Qt.ControlModifier);
            win.next("kde-closed");
            return;
        case "kde-closed":
            if (win.settingsOpen) return win.later("Ctrl+W closes the settings tab");
            win.key(Qt.Key_Comma, Qt.ControlModifier | Qt.ShiftModifier);
            win.next("kde-standard");
            return;
        case "kde-standard":
            if (!win.settingsOpen) return win.later("Ctrl+Shift+, opens the settings");
            if (win.quitSeen) return win.fail("quit before Ctrl+Q");
            // With the tray on, a CLOSE of the window only hides it: Ctrl+Q must quit all the same.
            win.trayAvailable = true;
            win.next("kde-quit");
            return;
        // Every press, not one of several: a key registered more than once is handed to its owners in turn.
        case "kde-quit":
            for (let i = 1; i <= 4; ++i) {
                win.quitSeen = false;
                win.key(Qt.Key_Q, Qt.ControlModifier);
                if (!win.quitSeen) return win.fail("Ctrl+Q did not quit on press " + i + (win.visible ? "" : " (it hid the window)"));
            }
            win.quitSeen = false;
            win.kdeModal = Qt.createQmlObject("import QtQuick.Controls\nPopup { modal: true; focus: true; width: 100; height: 100 }",
                                              win.contentItem, "shortcuts_ui_modal.qml");
            win.kdeModal.open();
            win.next("kde-modal");
            return;
        case "kde-modal":
            if (!win.kdeModal.opened) return win.later("a modal popup");
            win.key(Qt.Key_Q, Qt.ControlModifier);
            win.next("quit");
            return;
        case "find": {
            // Ctrl+K: the keyboard is in the search field.
            const search = win.searchField();
            if (!search) return win.later("the search field");
            if (search.activeFocus) return win.fail("the search field has the keyboard at the start");
            win.key(Qt.Key_K, Qt.ControlModifier);
            if (!search.activeFocus) return win.fail("Ctrl+K does not focus the search field");
            // The platform's Find does the same from anywhere.
            win.contentItem.forceActiveFocus();
            if (search.activeFocus) return win.fail("the focus should have left the search field");
            win.key(Qt.Key_F, Qt.ControlModifier);
            if (!search.activeFocus) return win.fail("Ctrl+F does not focus the search field");
            // Typing searches and nothing else: no chat opens and the keyboard stays in the
            // field, also after Kirigami's own accept delay (his report of 2026-10-16: the first
            // letter opened a chat and its composer took the keyboard).
            win.before = App.timeline.conversationId;
            win.key(Qt.Key_A, Qt.NoModifier);
            if (search.text !== "a") return win.fail("the letter typed is not in the search field: " + search.text);
            win.typedAt = Date.now();
            win.next("typed");
            return;
        }
        case "typed": {
            const search = win.searchField();
            if (App.timeline.conversationId !== win.before) return win.fail("typing a letter into the search field opened a chat");
            if (!search.activeFocus) return win.fail("typing a letter into the search field took the keyboard away");
            if (Date.now() - win.typedAt < 1000) return win.later("the search field keeps the keyboard past the accept delay");
            win.key(Qt.Key_Backspace, Qt.NoModifier);
            if (search.text !== "") return win.fail("Backspace did not empty the search field: " + search.text);
            win.next("cleared");
            return;
        }
        case "cleared": {
            if (App.conversationAt(0) !== win.first) return win.later("the whole list back after the search is emptied");
            if (App.timeline.conversationId !== win.before) return win.fail("emptying the search field opened a chat");
            // Enter in the search field: the first chat opens, the composer has the keyboard.
            win.key(Qt.Key_Return, Qt.NoModifier);
            win.next("switched");
            return;
        }
        case "switched": {
            if (App.timeline.conversationId !== win.first) return win.later("the first chat opened by Enter");
            const area = win.composerField();
            if (!area || !area.activeFocus) return win.later("the composer has the keyboard after the quick switch");
            if (win.searchField().text !== "") return win.fail("the search field is cleared after the switch");
            win.next("next");
            return;
        }
        case "next":
            // With the composer focused: the next chat, then the previous one, by every key.
            win.key(Qt.Key_Down, Qt.AltModifier);
            win.next("next-opened");
            return;
        case "next-opened":
            if (App.timeline.conversationId !== win.second) return win.later("Alt+Down opens the next chat");
            if (!win.composerField().activeFocus) return win.fail("Alt+Down moved the keyboard out of the composer");
            win.key(Qt.Key_Up, Qt.AltModifier);
            win.next("previous-opened");
            return;
        case "previous-opened":
            if (App.timeline.conversationId !== win.first) return win.later("Alt+Up opens the previous chat");
            // The tab keys are not the list's any more: with one tab in the group Ctrl+Tab, Ctrl+Shift+Tab,
            // Ctrl+PgDn and Ctrl+PgUp change nothing and open no switcher (the list keeps Alt+Up and Alt+Down).
            win.key(Qt.Key_Tab, Qt.ControlModifier);
            win.key(Qt.Key_Tab, Qt.ControlModifier | Qt.ShiftModifier);
            win.key(Qt.Key_PageDown, Qt.ControlModifier);
            win.key(Qt.Key_PageUp, Qt.ControlModifier);
            win.next("ctrl-tab");
            return;
        case "ctrl-tab":
            win.waits += 1;
            if (win.waits < 10) return;
            if (App.timeline.conversationId !== win.first) return win.fail("a tab key of the group stepped the list to " + App.timeline.conversationId);
            if (win.tabSwitch.visible) return win.fail("the switcher opened for a group of one tab");
            if (!win.composerField().activeFocus) return win.fail("the tab keys moved the keyboard out of the composer");
            // The first row has no row above it: nothing happens, nothing wraps.
            win.key(Qt.Key_Up, Qt.AltModifier);
            win.next("top");
            return;
        case "top":
            win.waits += 1;
            if (win.waits < 10) return;
            if (App.timeline.conversationId !== win.first) return win.fail("Alt+Up on the first chat went to " + App.timeline.conversationId);
            // A dialog has the keyboard to itself.
            win.chatPage.askClear();
            win.next("dialog");
            return;
        case "dialog": {
            const dialog = win.chatPage.deleteDialog;
            if (!dialog || !dialog.opened) return win.later("the dialog");
            win.key(Qt.Key_Down, Qt.AltModifier);
            win.next("dialog-held");
            return;
        }
        case "dialog-held":
            win.waits += 1;
            if (win.waits < 10) return;
            if (App.timeline.conversationId !== win.first) return win.fail("Alt+Down opened a chat behind a dialog");
            win.chatPage.deleteDialog.close();
            win.next("dialog-closed");
            return;
        case "dialog-closed":
            if (win.chatPage.deleteDialog && win.chatPage.deleteDialog.opened) return win.later("the dialog closes");
            // (Its closing transition is over a moment later.)
            win.waits += 1;
            if (win.waits < 20) return;
            win.next("order");
            return;
        case "order": {
            // The tab order of the window: search, conversations, timeline, composer, and
            // back with Shift+Tab.
            const search = win.searchField();
            win.key(Qt.Key_K, Qt.ControlModifier);
            if (!search.activeFocus) return win.fail("Ctrl+K does not focus the search field: keys " + win.keysActive + ", focus in " + win.activeFocusItem + ", overlay " + win.inOverlay(win.activeFocusItem) + ", active " + win.active + ", dialog " + win.chatPage.deleteDialog);
            // (A list is a focus scope: it has the keyboard while a row of it does.)
            const rows = win.pageStack.get(0).conversations;
            const timeline = win.chatPage.timeline.rowList;
            const composer = win.chatPage.composer.firstStop;
            const at = (what, item) => {
                if (!item.activeFocus) {
                    win.fail("the keyboard should be in " + what + ", it is in " + win.activeFocusItem);
                    return false;
                }
                return true;
            };
            // (The fixture has an archived chat: the list's last row, the way into the archive,
            // is a stop of its own between the conversations and the timeline.)
            const entry = win.pageStack.get(0).archiveEntry;
            if (entry === null) return win.fail("the way into the archive is not there");
            win.key(Qt.Key_Tab, Qt.NoModifier);
            if (!at("the conversations after the search field", rows)) return;
            if (entry.activeFocus) return win.fail("the keyboard should be in the conversations, not in the way into the archive");
            win.key(Qt.Key_Tab, Qt.NoModifier);
            if (!at("the way into the archive after the conversations", entry)) return;
            win.key(Qt.Key_Tab, Qt.NoModifier);
            if (!at("the timeline after the way into the archive", timeline)) return;
            win.key(Qt.Key_Tab, Qt.NoModifier);
            if (!at("the composer after the timeline", composer)) return;
            win.key(Qt.Key_Backtab, Qt.ShiftModifier);
            if (!at("the timeline before the composer", timeline)) return;
            win.key(Qt.Key_Backtab, Qt.ShiftModifier);
            if (!at("the way into the archive before the timeline", entry)) return;
            win.key(Qt.Key_Backtab, Qt.ShiftModifier);
            if (!at("the conversations before the way into the archive", rows)) return;
            if (entry.activeFocus) return win.fail("the keyboard should be in the conversations, not in the way into the archive");
            win.key(Qt.Key_Backtab, Qt.ShiftModifier);
            if (!at("the search field before the conversations", search)) return;
            win.next("rows");
            return;
        }
        case "rows": {
            // The conversations take Down and Enter: the row below the open one opens.
            win.key(Qt.Key_Tab, Qt.NoModifier);
            const list = win.pageStack.get(0).conversations;
            if (!list.activeFocus) return win.fail("the keyboard is not in the list");
            const from = list.currentIndex;
            win.key(Qt.Key_Down, Qt.NoModifier);
            if (list.currentIndex !== from + 1) return win.fail("Down from row " + from + ": current " + list.currentIndex);
            win.rowOpened = list.currentIndex;
            win.key(Qt.Key_Return, Qt.NoModifier);
            win.next("row-opened");
            return;
        }
        case "row-opened":
            if (App.timeline.conversationId !== App.conversationAt(win.rowOpened)) return win.later("Enter opens the current row of the list");
            win.next("menu-find");
            return;
        case "menu-find": {
            // The chats that are not open: the ones with news, and one without.
            const list = win.pageStack.get(0).conversations;
            win.openBefore = App.timeline.conversationId;
            win.menuUnread = -1;
            win.menuRead = -1;
            win.otherUnread = [];
            for (let i = 0; i < list.count; i++) {
                const row = list.itemAtIndex(i);
                if (!row || row.conversationId === win.openBefore) continue;
                if (row.unread > 0 && win.menuUnread < 0) {
                    win.menuUnread = i;
                    win.unreadId = row.conversationId;
                } else if (row.unread > 0) {
                    win.otherUnread.push(row.conversationId);
                } else if (!row.markedUnread && win.menuRead < 0) {
                    win.menuRead = i;
                }
            }
            if (win.menuUnread < 0 || win.menuRead < 0) return win.fail("the fixture has no chat with news and no chat without that is not open: " + win.menuUnread + ", " + win.menuRead);
            win.next("menu-none");
            return;
        }
        case "menu-none": {
            // A chat with nothing unread still offers its copy actions and, on the fixture's
            // account (its sync is on), Archive, Pin, Mute and Mark as Unread (A10d), without
            // "Mark as Read".
            const page = win.pageStack.get(0);
            const list = page.conversations;
            list.forceActiveFocus();
            list.currentIndex = win.menuRead;
            const row = list.itemAtIndex(win.menuRead);
            if (!win.ev.mouseClick(row, row.width / 2, row.height / 2, Qt.RightButton, Qt.NoModifier, -1)) return win.fail("the window took no mouse event");
            win.next("menu-none-open");
            return;
        }
        case "menu-none-open": {
            const page = win.pageStack.get(0);
            if (!page.rowMenu.opened) return win.later("a right click opens the menu of a chat with nothing unread");
            if (page.markReadEntry.visible) return win.fail("Mark as Read on a chat with nothing unread");
            if (App.timeline.conversationId !== win.openBefore) return win.fail("a right click opened the chat");
            if (!page.archiveMenuEntry.visible || !page.archiveMenuEntry.enabled) return win.fail("Archive is not offered by the fixture's account");
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("menu-none-closed");
            return;
        }
        case "menu-none-closed": {
            const page = win.pageStack.get(0);
            if (page.rowMenu.visible) return win.later("Escape closes the menu");
            win.next("menu-key");
            return;
        }
        case "menu-key": {
            // The Menu key on the current row of a chat with news: its menu, with the entry.
            const page = win.pageStack.get(0);
            const list = page.conversations;
            list.forceActiveFocus();
            list.currentIndex = win.menuUnread;
            win.key(Qt.Key_Menu, Qt.NoModifier);
            win.next("menu-key-open");
            return;
        }
        case "menu-key-open": {
            const page = win.pageStack.get(0);
            if (!page.rowMenu.opened) return win.later("the Menu key opens the menu of the current row");
            if (page.rowMenu.conversationId !== win.unreadId) return win.fail("the menu is for chat " + page.rowMenu.conversationId + ", not " + win.unreadId);
            if (!page.markReadEntry.visible || page.markReadEntry.text !== "Mark as Read") return win.fail("the entry: visible " + page.markReadEntry.visible + ", text " + page.markReadEntry.text);
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("menu-key-closed");
            return;
        }
        case "menu-key-closed": {
            const page = win.pageStack.get(0);
            if (page.rowMenu.visible) return win.later("Escape closes the menu");
            if (!page.conversations.activeFocus) {
                let chain = "";
                for (let i = win.activeFocusItem; i; i = i.parent) chain += " > " + i;
                return win.fail("the keyboard did not return to the list, it is in " + chain + "; menu " + page.rowMenu.visible + " sub " + page.muteSub.visible);
            }
            // A right click on a row of a chat with news.
            const row = page.conversations.itemAtIndex(win.menuUnread);
            if (!win.ev.mouseClick(row, row.width / 2, row.height / 2, Qt.RightButton, Qt.NoModifier, -1)) return win.fail("the window took no mouse event");
            win.next("menu-click-open");
            return;
        }
        case "menu-click-open": {
            const page = win.pageStack.get(0);
            if (!page.rowMenu.opened) return win.later("a right click opens the menu of the row");
            if (page.rowMenu.conversationId !== win.unreadId || !page.markReadEntry.visible) return win.fail("the menu of a right click is not the row's");
            if (App.timeline.conversationId !== win.openBefore) return win.fail("a right click opened the chat");
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("menu-click-closed");
            return;
        }
        case "menu-click-closed": {
            const page = win.pageStack.get(0);
            if (page.rowMenu.visible) return win.later("Escape closes the menu");
            page.conversations.forceActiveFocus();
            page.conversations.currentIndex = win.menuUnread;
            // Shift+F10, then the entry by the keyboard: Down, Enter.
            win.key(Qt.Key_F10, Qt.ShiftModifier);
            win.next("menu-f10-open");
            return;
        }
        case "menu-f10-open": {
            const page = win.pageStack.get(0);
            if (!page.rowMenu.opened) return win.later("Shift+F10 opens the menu of the current row");
            // (A chat is open and this one has no tab: "Open to the Side" is the menu's first entry, "Mark as Read"
            // the next. The step used to land on the first entry, which opened the chat beside and read it.)
            win.key(Qt.Key_Down, Qt.NoModifier);
            if (page.openBesideEntry.visible) win.key(Qt.Key_Down, Qt.NoModifier);
            win.key(Qt.Key_Return, Qt.NoModifier);
            win.next("menu-marked");
            return;
        }
        case "menu-marked": {
            // The chat is read; it was not opened; the other chats keep their news.
            const page = win.pageStack.get(0);
            const list = page.conversations;
            if (page.rowMenu.visible) return win.later("the entry closes the menu");
            const find = id => {
                for (let i = 0; i < list.count; i++) {
                    const row = list.itemAtIndex(i);
                    if (row && row.conversationId === id) return row;
                }
                return null;
            };
            const row = find(win.unreadId);
            if (!row) return win.fail("the chat's row is gone");
            if (row.unread > 0) return win.later("Mark as Read clears the chat's unread count");
            if (App.timeline.conversationId !== win.openBefore) return win.fail("Mark as Read opened the chat");
            for (const id of win.otherUnread) {
                const other = find(id);
                if (other && other.unread === 0) return win.fail("another chat was marked read too");
            }
            // The chat has nothing unread now: its menu keeps the copy actions, without "Mark as Read".
            list.currentIndex = win.menuUnread;
            win.key(Qt.Key_Menu, Qt.NoModifier);
            win.next("menu-marked-open");
            return;
        }
        case "menu-marked-open": {
            const page = win.pageStack.get(0);
            if (!page.rowMenu.opened) return win.later("the Menu key opens the menu of a chat just read");
            if (page.markReadEntry.visible) return win.fail("a chat just read still offers Mark as Read");
            win.key(Qt.Key_Escape, Qt.NoModifier);
            win.next("menu-marked-closed");
            return;
        }
        case "menu-marked-closed": {
            const page = win.pageStack.get(0);
            if (page.rowMenu.visible) return win.later("Escape closes the menu");
            win.next("names");
            return;
        }
        case "names": {
            const bad = win.unnamed(win.contentItem);
            if (bad.length > 0) return win.fail("without an accessible name: " + bad.join("; "));
            win.key(Qt.Key_Comma, Qt.ControlModifier);
            win.next("settings");
            return;
        }
        case "settings":
            if (win.settingsPage === null || !win.settingsOpen) return win.later("Ctrl+, opens the settings");
            win.next("settings-names");
            return;
        case "settings-names": {
            win.waits += 1;
            if (win.waits < 10) return;
            const bad = win.unnamed(win.settingsPage);
            if (bad.length > 0) return win.fail("settings without an accessible name: " + bad.join("; "));
            if (win.quitSeen) return win.fail("quit before Ctrl+Q");
            win.key(Qt.Key_Q, Qt.ControlModifier);
            win.next("quit");
            return;
        }
        case "quit":
            if (!win.quitSeen) return win.later("Ctrl+Q asks to quit");
            // Not 0: that is what the app ends with when its window closes by itself, which proves nothing.
            Qt.exit(SCRIPT_ENDED);
            return;
        }
    }

    Timer {
        interval: 180000
        running: true
        onTriggered: win.fail("timeout in step " + win.step)
    }
}
"##;

/// The exit code of a script that reached its last step (`SCRIPT_ENDED` in it).
const SCRIPT_ENDED: i32 = 3;
const KDE_RUN: &str = "KOURIER_SHORTCUTS_UI_KDE";

/// The same binary again under KDE's platform theme and widget style, with a home of its own.
fn passes_under_kde() -> bool {
    let home = std::env::temp_dir().join(format!("shortcuts-ui-{}", std::process::id()));
    for dir in ["config", "data", "cache", "state"] {
        std::fs::create_dir_all(home.join(dir)).expect("a private directory");
    }
    let out = std::process::Command::new(std::env::current_exe().expect("this binary"))
        .env(KDE_RUN, "1")
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("QT_QPA_PLATFORMTHEME", "kde")
        .env("QT_QUICK_CONTROLS_STYLE", "org.kde.desktop")
        .output()
        .expect("run under the KDE theme");
    let said = String::from_utf8_lossy(&out.stderr);
    print!("{}", String::from_utf8_lossy(&out.stdout));
    eprint!("{said}");
    let errors = support::script_errors(&said);
    for line in &errors {
        println!("    script error: {line}");
    }
    let _ = std::fs::remove_dir_all(&home);
    out.status.success() && errors.is_empty()
}

fn main() {
    support::answer_list("shortcuts_ui");
    let kde = std::env::var_os(KDE_RUN).is_some();
    // This test shows a window: always offscreen, whatever the session's platform is.
    // SAFETY: single-threaded test binary, before the app and Qt start.
    unsafe { std::env::set_var("QT_QPA_PLATFORM", "offscreen") };
    // What the script says when it fails must reach the test's output.
    // SAFETY: as above.
    unsafe { std::env::set_var("QT_FORCE_STDERR_LOGGING", "1") };
    let app = App::start(StartOptions {
        launch: Launch::Fixture(FixtureOptions {
            messages_per_conversation: 20,
            ..FixtureOptions::default()
        }),
        ..StartOptions::default()
    })
    .expect("start the app");
    let handle = app.handle();

    cxx_qt::init_crate!(kourier_qt);
    kourier_qt::set_context(UiContext {
        app: handle.clone(),
    });
    kourier_qt::set_options(UiOptions::default());
    let mut qt = QGuiApplication::new();

    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        kourier_qt::install_image_provider(engine.as_mut());
        engine.load_data(
            &QByteArray::from(
                SCRIPT
                    .replace("KDE_RUN", if kde { "true" } else { "false" })
                    .replace("SCRIPT_ENDED", &SCRIPT_ENDED.to_string())
                    .as_str(),
            ),
            &QUrl::from("qrc:/qt/qml/app/kourier/qml/shortcuts_ui_test.qml"),
        );
    }
    let code = qt.as_mut().map_or(1, |q| q.exec());
    drop(engine);
    kourier_qt::media::set_store(None);
    if code != SCRIPT_ENDED {
        println!(
            "test the keyboard shortcuts ... FAILED (exit {code})\n\ntest result: FAILED. 0 passed; 1 failed"
        );
        std::process::exit(1);
    }

    app.shutdown();
    if !kde && !passes_under_kde() {
        println!(
            "test the keyboard shortcuts under the KDE theme ... FAILED\n\ntest result: FAILED. 0 passed; 1 failed"
        );
        std::process::exit(1);
    }
    println!("test the keyboard shortcuts ... ok\n\ntest result: ok. 1 passed; 0 failed");
}
