pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// ONE instance; chatModel switches conversations (§8.3).
Kirigami.Page {
    id: page
    required property TimelineModel chatModel
    required property ComposerController composerModel
    // The group this page belongs to (`App.layout.groups`), the pool slot of its models and whether the
    // group is the focused one ("focus decides": only that group's chat is read and marked).
    property int groupId: 0
    property int slot: 0
    property bool focused: true

    readonly property bool open: page.chatModel.conversationId !== 0
    // The conversation has a disappearing-message timer, or offers one to set.
    readonly property bool hasTimer: page.chatModel.timerSecs > 0
    readonly property bool timerOffered: page.chatModel.timerOptions.length > 0
    // The conversation takes timers besides the ones its menu lists.
    readonly property bool timerCustom: page.chatModel.timerCustomMax > 0

    // ---- the details page (people pages P1; architecture §8.3; since L7b a TAB of the layout) ----
    // A person's or a group's page is the window's ONE details tab (`DetailsTab`, `App.layout.details*`): it stands in the
    // page area of a group in place of that group's chat. These names stay as thin forwards for the tests and the
    // fixture pages: `panelOpen` is "the tab is shown and this page is its group's or its origin chat's", `panel` the
    // window's one `DetailsPanel`.
    property DetailsTab details: null
    readonly property bool panelOpen: App.layout.detailsGroup !== 0 && (page.groupId === App.layout.detailsGroup || (App.layout.detailsOrigin !== 0 && page.chatModel.conversationId === App.layout.detailsOrigin))
    // The window's one panel, once it was made (tests read it; `levels` is empty and it is hidden while no tab shows it).
    readonly property DetailsPanel panel: page.details?.panel ?? null
    // The header's clickable items (Kirigami makes one for the page's own toolbar and one for the
    // global toolbar): the keyboard returns to the one on screen.
    property var headerItems: []
    // The header opens the details panel: a 1:1 chat (and Note to Self) shows the person, a
    // group the group. (A channel or a broadcast list has no page: its header stays a title.)
    readonly property bool detailsShown: page.open && page.chatModel.hasDetails
    // A 1:1 chat (and Note to Self) has a person to show.
    readonly property bool personShown: page.open && !page.chatModel.isGroup

    // What a screen reader says for the header: the chat's name WITHOUT WhatsApp's "~" mark
    // (`Style.unmarked`: the mark is for labels, a screen reader would say "tilde"; W6a2 PRIV-1,
    // G1), and "Details of <name>" while the header opens the details. A function of its inputs
    // so `qml_smoke` (`checkMarkedNames`) can hand it a marked name.
    function headerName(title: string, details: bool): string {
        const name = Style.unmarked(title);
        return details ? L10n.i18nc("@action:button the chat's header opens the page of the person or the group, %1 its name", "Details of %1", name) : name;
    }

    // The header item that is on screen now, or null.
    function shownHeader(): Item {
        const w = page.Window.window;
        for (const item of page.headerItems) {
            if (!item || !item.visible || !w) {
                continue;
            }
            const p = item.mapToItem(null, item.width / 2, item.height / 2);
            if (p.x >= 0 && p.x < w.width && p.y >= 0 && p.y < w.height) {
                return item;
            }
        }
        return null;
    }

    // Opens the details tab on the page of the open chat: the group's, or the person's.
    function openDetails(): void {
        if (page.detailsShown) {
            page.details?.open(page, "");
        }
    }

    // A sender's name or picture, or a mention, in the timeline: that person's page (the details tab opens beside
    // this chat's tab; when it already stands beside the chat on screen the page STACKS on what it shows, so Back
    // returns to the group's page or the members level as they were: `DetailsTab.open`).
    function openSender(user: string): void {
        if (page.open) {
            page.details?.open(page, user);
        }
    }

    // The person `user`'s page as a sender's with the level of their safety number on top (P5a: the message menu's entry
    // of a paused send, BQ-3).
    function openSafety(user: string): void {
        page.openSender(user);
        // (Her page was asked for just now: the level opens when it has come, and only if it is hers.)
        if (page.panelOpen && page.panel && page.panel.level === "person") {
            page.panel.safetyWanted = user;
        }
    }

    // Closes the details tab at any level; the keyboard goes back to what opened it when `returnFocus`.
    function closeDetails(returnFocus: bool): void {
        if (page.panelOpen) {
            page.details?.close(returnFocus);
        }
    }

    function toggleDetails(): void {
        if (page.panelOpen) {
            page.closeDetails(true);
        } else {
            page.openDetails();
        }
    }

    // (The person page's first names, kept as they are: the fixture page and the tests of the
    // person page call them.)
    function openPerson(): void {
        page.openDetails();
    }
    function closePerson(returnFocus: bool): void {
        page.closeDetails(returnFocus);
    }
    function togglePerson(): void {
        page.toggleDetails();
    }

    // Where the keyboard goes back to when the details tab that this page opened goes: what opened it
    // ("composer": a click on a sender or a mention, "row": the message menu of a row, else the header's button).
    function takeFocus(opener: string, message: real): bool {
        if (opener === "row") {
            // (The chat was hidden behind the page, its rows made again: the row the menu was about becomes current again.)
            if (message !== 0 && timelineView.focusMessage(message)) {
                return true;
            }
            timelineView.rowList.forceActiveFocus();
            return message === 0;
        } else if (opener === "composer") {
            composer.focusInput();
        } else {
            // (The header of a chat that just came back is made a moment later: false until it is there.)
            const header = page.shownHeader();
            if (header === null) {
                return false;
            }
            header.forceActiveFocus();
        }
        return true;
    }

    // Back (the toolbar's arrow, Alt+Left) is the details page's while it is shown: it goes one level back and
    // at the bottom level shows the origin chat's tab. True when the page took the Back.
    function goBack(): bool {
        return page.panelOpen && (page.details?.goBack() ?? false);
    }
    onBackRequested: event => {
        if (page.goBack()) {
            event.accepted = true;
        }
    }

    // The disappearing-message menu, below the header at the page's trailing edge.
    function openTimerMenu(): void {
        timerMenu.popup(page, Math.max(0, page.width - timerMenu.width - Kirigami.Units.largeSpacing), Kirigami.Units.smallSpacing);
    }

    // The dialogs of the chat's own actions, created when asked for (tests read the last one).
    property TimerDialog timerDialog: null
    property ChatDeleteDialog deleteDialog: null

    // A custom disappearing-message time, within the range the conversation states.
    function openCustomTimer(): void {
        if (!page.timerCustom) {
            return;
        }
        page.timerDialog = timerComponent.createObject(page, {
            "min": page.chatModel.timerCustomMin,
            "max": page.chatModel.timerCustomMax,
            "step": page.chatModel.timerCustomStep,
            "current": page.chatModel.timerSecs
        }) as TimerDialog;
        page.timerDialog?.open();
    }

    // The same for another chat's timer (a page of the details panel names its own chat and its
    // range, which need not be the open chat's: a member's 1:1 chat opened from a group).
    function openCustomTimerFor(conversation: real, min: int, max: int, step: int, current: int): void {
        if (conversation <= 0 || max <= 0) {
            return;
        }
        page.timerDialog = timerComponent.createObject(page, {
            "conversation": conversation,
            "min": min,
            "max": max,
            "step": step,
            "current": current
        }) as TimerDialog;
        page.timerDialog?.open();
    }

    // Asks before the chat's messages are deleted for this account.
    function askClear(): void {
        page.deleteDialog = chatDeleteComponent.createObject(page, {
            "remove": false
        }) as ChatDeleteDialog;
        page.deleteDialog?.open();
    }

    // Asks before the chat is deleted for this account.
    function askDelete(): void {
        page.deleteDialog = chatDeleteComponent.createObject(page, {
            "remove": true
        }) as ChatDeleteDialog;
        page.deleteDialog?.open();
    }

    Component {
        id: timerComponent
        TimerDialog {
            onClosed: destroy()
        }
    }
    Component {
        id: chatDeleteComponent
        ChatDeleteDialog {
            chatModel: page.chatModel
            onClosed: destroy()
        }
    }

    title: page.chatModel.title
    padding: 0
    Kirigami.Theme.colorSet: Kirigami.Theme.View
    Kirigami.Theme.inherit: false

    titleDelegate: Item {
        id: headerButton
        visible: page.open
        Layout.fillWidth: true
        implicitWidth: headerRow.implicitWidth
        implicitHeight: headerRow.implicitHeight
        activeFocusOnTab: page.detailsShown
        Accessible.role: Accessible.Button
        Accessible.name: page.headerName(page.chatModel.title, page.detailsShown)
        Accessible.focusable: page.detailsShown
        Accessible.onPressAction: page.toggleDetails()
        objectName: "chatHeader"
        Component.onCompleted: page.headerItems = page.headerItems.concat([headerButton])
        Component.onDestruction: page.headerItems = page.headerItems.filter(i => i !== headerButton)
        Keys.onSpacePressed: event => {
            if (page.detailsShown) {
                page.toggleDetails();
                event.accepted = true;
            }
        }
        Keys.onReturnPressed: event => {
            if (page.detailsShown) {
                page.toggleDetails();
                event.accepted = true;
            }
        }
        // The keypad's Enter is another key than Return.
        Keys.onEnterPressed: event => {
            if (page.detailsShown) {
                page.toggleDetails();
                event.accepted = true;
            }
        }
        HoverHandler {
            enabled: page.detailsShown
            cursorShape: Qt.PointingHandCursor
        }
        TapHandler {
            enabled: page.detailsShown
            onTapped: page.toggleDetails()
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Kirigami.Units.smallSpacing
            visible: headerButton.activeFocus
            color: "transparent"
            radius: Kirigami.Units.cornerRadius
            border.width: 1
            border.color: Kirigami.Theme.highlightColor
        }

        RowLayout {
            id: headerRow
            anchors.fill: parent
            spacing: Kirigami.Units.largeSpacing

            ColumnLayout {
                spacing: 0
                Layout.fillWidth: true
                RowLayout {
                    spacing: Kirigami.Units.smallSpacing
                    Layout.fillWidth: true

                    QQC2.Label {
                        text: page.chatModel.subtitle
                        elide: Text.ElideRight
                        font: Kirigami.Theme.smallFont
                        color: page.chatModel.typing ? Style.readable(Kirigami.Theme.highlightColor, Kirigami.Theme.backgroundColor) : Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                        textFormat: Text.PlainText
                        // As wide as its text when there is room; the marks follow it.
                        Layout.maximumWidth: Math.ceil(implicitWidth)
                        Layout.fillWidth: true
                        Layout.horizontalStretchFactor: 1000
                    }
                    Kirigami.Icon {
                        visible: page.chatModel.muted
                        source: Icons.mute
                        implicitWidth: Kirigami.Units.iconSizes.small
                        implicitHeight: Kirigami.Units.iconSizes.small
                        color: timerLabel.color
                        isMask: true
                        Accessible.name: L10n.i18nc("@info accessible", "Muted")
                    }
                    // The timer mark: messages here disappear after this long.
                    Kirigami.Icon {
                        visible: page.hasTimer
                        source: "chronometer"
                        implicitWidth: Kirigami.Units.iconSizes.small
                        implicitHeight: Kirigami.Units.iconSizes.small
                        color: timerLabel.color
                        isMask: true
                    }
                    QQC2.Label {
                        id: timerLabel
                        visible: page.hasTimer
                        text: page.chatModel.timerLabel
                        font: Kirigami.Theme.smallFont
                        color: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                        textFormat: Text.PlainText
                        Accessible.name: L10n.i18nc("@info accessible", "Messages disappear after %1", page.chatModel.timerLabel)
                    }
                    Item {
                        Layout.fillWidth: true
                        Layout.horizontalStretchFactor: 1
                    }
                }
            }
    
        }
    }

    actions: [
        Kirigami.Action {
            icon.name: "chronometer"
            text: L10n.i18nc("@action:button", "Disappearing Messages")
            displayHint: Kirigami.DisplayHint.IconOnly
            visible: page.open && page.timerOffered
            // Off while the account's network holds back what is sent (the core refuses the
            // change then); the tooltip says why.
            enabled: visible && page.chatModel.timerHeld === ""
            tooltip: page.chatModel.timerHeld
            onTriggered: page.openTimerMenu()
        },
        // Beside this chat: starts the chooser (the window asks which chat; the pick opens a new group at
        // the right of this one). Kept in the toolbar next to Swap and Close (his "Chat header icon").
        Kirigami.Action {
            id: besideAction

            objectName: "besideAction"
            icon.name: "view-split-left-right"
            text: L10n.i18nc("@action:button", "Open to the Side")
            displayHint: Kirigami.DisplayHint.IconOnly | Kirigami.DisplayHint.KeepVisible
            visible: page.open
            enabled: visible
            // (The window's keys are F3 and Ctrl+\; an action's own shortcut would be ambiguous with them.)
            tooltip: L10n.i18nc("@info:tooltip, %1 a keyboard shortcut", "Open to the Side (%1)", "F3")
            onTriggered: page.chooseBesideAsked()
        },
        // The two groups exchange places (the layout does it; the drafts and files stay with their chats).
        // Shown while exactly two groups stand.
        Kirigami.Action {
            id: swapAction

            objectName: "swapAction"
            icon.name: "exchange-positions"
            text: L10n.i18nc("@action:button", "Swap Chats")
            displayHint: Kirigami.DisplayHint.IconOnly | Kirigami.DisplayHint.KeepVisible
            visible: page.open && App.layout.groupCount === 2
            enabled: visible
            onTriggered: page.swapChatsAsked()
        },
        // Search in this chat only (G1i): the list's search field takes the keyboard with a chip
        // naming the chat. Not shown (not merely greyed) for a protected chat: it offers no search.
        Kirigami.Action {
            icon.name: "edit-find"
            text: L10n.i18nc("@action:inmenu", "Search in Chat")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.chatModel.chatSearchable
            enabled: visible
            // (The window's key is Ctrl+Shift+F; an action's own shortcut would be ambiguous with it.)
            tooltip: L10n.i18nc("@info:tooltip, %1 a keyboard shortcut", "Search in Chat (%1)", "Ctrl+Shift+F")
            onTriggered: page.searchAsked()
        },
        // What the chat offers of the settings the phone shares (A10d), from the core's offer for
        // the open chat: Mark as Unread, Pin, Mute (with its times), Archive. All in the overflow
        // menu. An entry the chat does not offer is not shown; one the sync switch greys says why
        // in its tooltip and in the line below the entries.
        Kirigami.Action {
            icon.name: Icons.markUnread
            text: L10n.i18nc("@action:inmenu", "Mark as Unread")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.shown === true && page.offer.hasUnread !== true
            enabled: page.offer.on === true
            tooltip: page.offer.on === true ? "" : Style.plain(page.offer.why)
            onTriggered: App.setMarkedUnread(page.chatModel.conversationId, true)
        },
        Kirigami.Action {
            id: pinAction

            readonly property bool pinned: page.offer.pinned === true
            icon.name: pinAction.pinned ? "window-unpin" : "pin"
            text: pinAction.pinned ? L10n.i18nc("@action:inmenu", "Unpin") : L10n.i18nc("@action:inmenu", "Pin")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.shown === true
            enabled: page.offer.on === true && (pinAction.pinned || page.offer.pinAtLimit !== true)
            tooltip: pinAction.enabled ? "" : Style.plain(page.offer.on === true ? page.offer.pinWhy : page.offer.why)
            onTriggered: App.setPinned(page.chatModel.conversationId, !pinAction.pinned)
        },
        // Mute with its times (Signal Desktop's order) while the chat can be muted and the sync is
        // on; the greyed flat entry below stands for the off state (a sub-menu's entries do not
        // inherit a parent's `enabled`).
        Kirigami.Action {
            icon.name: Icons.mute
            text: L10n.i18nc("@title:menu", "Mute")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.on === true && page.offer.muteOffered === true && page.offer.muted !== true
            enabled: visible
            Kirigami.Action {
                text: L10n.i18nc("@action:inmenu", "1 Hour")
                onTriggered: App.muteFor(page.chatModel.conversationId, "hour")
            }
            Kirigami.Action {
                text: L10n.i18nc("@action:inmenu", "8 Hours")
                onTriggered: App.muteFor(page.chatModel.conversationId, "eight")
            }
            Kirigami.Action {
                text: L10n.i18nc("@action:inmenu", "1 Day")
                onTriggered: App.muteFor(page.chatModel.conversationId, "day")
            }
            Kirigami.Action {
                text: L10n.i18nc("@action:inmenu", "1 Week")
                onTriggered: App.muteFor(page.chatModel.conversationId, "week")
            }
            Kirigami.Action {
                text: L10n.i18nc("@action:inmenu", "Until…")
                onTriggered: page.untilAsked(page.chatModel.conversationId, null)
            }
            Kirigami.Action {
                text: L10n.i18nc("@action:inmenu", "Always")
                onTriggered: App.muteFor(page.chatModel.conversationId, "always")
            }
        },
        Kirigami.Action {
            icon.name: Icons.mute
            text: L10n.i18nc("@action:inmenu", "Mute")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.shown === true && page.offer.on !== true && page.offer.muteOffered === true && page.offer.muted !== true
            enabled: false
            tooltip: Style.plain(page.offer.why)
        },
        // When a mute ends (his answer to question 1): a quiet line above Unmute.
        Kirigami.Action {
            text: page.offer.mutedLabel ? page.offer.mutedLabel : ""
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.muted === true && page.offer.mutedLabel !== undefined && page.offer.mutedLabel !== ""
            enabled: visible
            // An item of 18 grid units with the wrapping label inside (as the row menu's): an
            // unwrapped label would make the menu as wide as the whole sentence (M3).
            displayComponent: Item {
                implicitWidth: Kirigami.Units.gridUnit * 18
                implicitHeight: mutedText.implicitHeight + Kirigami.Units.smallSpacing * 2
                Accessible.role: Accessible.StaticText
                Accessible.name: mutedText.text

                QQC2.Label {
                    id: mutedText

                    anchors.fill: parent
                    anchors.leftMargin: Kirigami.Units.largeSpacing
                    anchors.rightMargin: Kirigami.Units.largeSpacing
                    verticalAlignment: Text.AlignVCenter
                    text: page.offer.mutedLabel ? page.offer.mutedLabel : ""
                    wrapMode: Text.WordWrap
                    textFormat: Text.PlainText
                    color: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                }
            }
        },
        Kirigami.Action {
            icon.name: Icons.unmute
            text: L10n.i18nc("@action:inmenu", "Unmute")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.shown === true && page.offer.muteOffered === true && page.offer.muted === true
            enabled: page.offer.on === true
            tooltip: page.offer.on === true ? "" : Style.plain(page.offer.why)
            onTriggered: App.unmute(page.chatModel.conversationId)
        },
        Kirigami.Action {
            id: archiveAction

            readonly property bool archived: page.offer.archived === true
            icon.name: archiveAction.archived ? Icons.unarchive : Icons.archive
            text: archiveAction.archived ? L10n.i18nc("@action:inmenu", "Unarchive") : L10n.i18nc("@action:inmenu", "Archive")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.shown === true
            enabled: page.offer.on === true
            tooltip: page.offer.on === true ? "" : Style.plain(page.offer.why)
            onTriggered: archiveAction.archived ? page.unarchiveAsked(page.chatModel.conversationId) : page.archiveAsked(page.chatModel.conversationId)
        },
        // Why the entries above are grey, or why Pin is: right under Archive, as in the row menu
        // (a wrapping label: the sentence is long). Known limit: Kirigami's overflow gives the page
        // no hook when the menu opens, so a screen reader is not told it (the row menu announces it).
        Kirigami.Action {
            text: page.offerLine
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offerLine !== ""
            enabled: visible
            // An item of 18 grid units with the wrapping label inside (as the row menu's): an
            // unwrapped label would make the menu as wide as the whole sentence (M3).
            displayComponent: Item {
                implicitWidth: Kirigami.Units.gridUnit * 18
                implicitHeight: offerText.implicitHeight + Kirigami.Units.smallSpacing * 2
                Accessible.role: Accessible.StaticText
                Accessible.name: offerText.text

                QQC2.Label {
                    id: offerText

                    anchors.fill: parent
                    anchors.leftMargin: Kirigami.Units.largeSpacing
                    anchors.rightMargin: Kirigami.Units.largeSpacing
                    verticalAlignment: Text.AlignVCenter
                    text: page.offerLine
                    wrapMode: Text.WordWrap
                    textFormat: Text.PlainText
                    color: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                }
            }
        },
        // Closes the group's active tab: this chat (the group goes with its last tab, the last group shows the
        // placeholder). Each tab has its own close button, so the toolbar shows no second one: the entry stands
        // last above the separator before the destructive ones.
        Kirigami.Action {
            id: closeAction

            objectName: "closeAction"
            icon.name: "view-close"
            text: L10n.i18nc("@action:button", "Close Chat")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open
            enabled: visible
            tooltip: L10n.i18nc("@info:tooltip, %1 a keyboard shortcut", "Close Chat (%1)", "Ctrl+W")
            onTriggered: page.closeChatAsked()
        },
        Kirigami.Action {
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.offer.shown === true
            enabled: visible
            separator: true
        },
        // What is done to the chat as a whole lives in the page's menu; both ask first.
        // While the chat's message history still arrives both wait, and the menu says why
        // (`chatModel.stillFilling`; link feedback L3).
        Kirigami.Action {
            icon.name: "edit-clear-history"
            text: L10n.i18nc("@action:inmenu", "Clear Chat History…")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open
            enabled: page.chatModel.stillFilling === ""
            tooltip: page.chatModel.stillFilling
            onTriggered: page.askClear()
        },
        Kirigami.Action {
            icon.name: "edit-delete"
            text: L10n.i18nc("@action:inmenu", "Delete Chat…")
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open
            enabled: page.chatModel.stillFilling === ""
            tooltip: page.chatModel.stillFilling
            onTriggered: page.askDelete()
        },
        Kirigami.Action {
            icon.name: "documentinfo"
            text: page.chatModel.stillFilling
            displayHint: Kirigami.DisplayHint.AlwaysHide
            visible: page.open && page.chatModel.stillFilling !== ""
            enabled: false
        }
    ]

    // The timers this conversation offers; the current one is checked.
    QQC2.Menu {
        id: timerMenu

        // In the window's scene (also on Wayland, and in headless screenshots).
        popupType: QQC2.Popup.Item
        title: L10n.i18nc("@title:menu", "Disappearing Messages")

        QQC2.MenuItem {
            enabled: false
            text: L10n.i18nc("@title:menu", "Messages Disappear After")
        }
        Instantiator {
            model: page.chatModel.timerOptions
            delegate: QQC2.MenuItem {
                id: option

                required property var modelData

                text: option.modelData.label
                checkable: true
                autoExclusive: true
                checked: option.modelData.secs === page.chatModel.timerSecs
                onTriggered: {
                    if (option.modelData.secs !== page.chatModel.timerSecs) {
                        App.setTimer(option.modelData.secs);
                    }
                    // The mark follows what the network confirms, not the click.
                    option.checked = Qt.binding(() => option.modelData.secs === page.chatModel.timerSecs);
                }
            }
            onObjectAdded: (index, object) => timerMenu.insertItem(index + 1, object as QQC2.MenuItem)
            onObjectRemoved: (index, object) => timerMenu.removeItem(object as QQC2.MenuItem)
        }
        // Any other time the network takes (the entries above are the ones its apps name).
        QQC2.MenuSeparator {
            visible: page.timerCustom
            height: visible ? implicitHeight : 0
        }
        QQC2.MenuItem {
            objectName: "timerCustom"
            visible: page.timerCustom
            // Disabled while hidden: the keyboard would reach an invisible item otherwise.
            enabled: visible
            height: visible ? implicitHeight : 0
            icon.name: "chronometer"
            text: L10n.i18nc("@action:inmenu", "Custom Time…")
            onTriggered: page.openCustomTimer()
        }
    }

    background: Rectangle {
        color: Kirigami.Theme.backgroundColor

        // The drawings behind the messages, in the color of the chat's account (Settings →
        // General). One tile per color, made the first time it is asked for: not at the start.
        Image {
            readonly property string tint: page.chatModel.tint

            anchors.fill: parent
            visible: page.open && App.settings.chatWallpaper && !Style.highContrast && tint !== ""
            source: visible ? "image://kourierart/doodle/" + tint.slice(1) : ""
            sourceSize: Qt.size(Style.doodleSide, Style.doodleSide)
            fillMode: Image.Tile
            horizontalAlignment: Image.AlignLeft
            verticalAlignment: Image.AlignTop
            opacity: visible ? Style.tintStrength(tint, Kirigami.Theme.backgroundColor, 0.12, 0.6) : 0
        }
    }

    // `--page=history`: keep the view at the oldest message while older pages load.
    property alias pinToOldest: timelineView.pinToOldest
    // The timeline's message popups (the fixture pages open them).
    property alias timeline: timelineView
    // The composer (tests drive it).
    readonly property alias composer: composer

    TimelineView {
        id: timelineView
        chatModel: page.chatModel
        composerModel: page.composerModel
        pane: page.slot
        anchors.fill: parent
        visible: page.open
        onComposerRequested: composer.focusInput()
        onPersonRequested: user => page.openSender(user)
        onSafetyRequested: user => page.openSafety(user)
    }

    ChatEmptyState {
        anchors.centerIn: parent
        width: parent.width - Kirigami.Units.gridUnit * 4
        visible: !page.open
    }

    // The menu asks: Archive, Unarchive or Mute "Until…" for the open chat `conv` (the window does
    // the work: `MainWindow`).
    signal archiveAsked(real conv)
    signal unarchiveAsked(real conv)
    signal untilAsked(real conv, var back)
    // The menu's "Search in Chat": the window brings the list's search field forward.
    signal searchAsked
    // The toolbar's "Open to the Side": the window starts its chooser.
    signal chooseBesideAsked
    // The toolbar's "Swap Chats" and "Close Chat": the window does them and moves the keyboard.
    signal swapChatsAsked
    signal closeChatAsked

    // What the open chat offers (the core's offer, a map; empty while no chat is open) and the
    // line under the menu's entries: why they are grey, else why Pin is.
    // (Read only while a chat is open: until the model has had a header the property is an invalid
    // variant, which QML must never read.)
    readonly property var offer: page.open ? page.chatModel.chatOffer : ({})
    readonly property string offerLine: page.offer.why ? page.offer.why : (page.offer.pinAtLimit === true && page.offer.pinned !== true && page.offer.pinWhy ? page.offer.pinWhy : "")

    // Files dragged in (Dolphin, the desktop) are attached to the message being written.
    DropArea {
        id: drop
        anchors.fill: parent
        enabled: page.open && composer.canAttach && !composer.blocked && !composer.editing
        keys: ["text/uri-list"]
        onDropped: event => {
            composer.attach(event.urls);
            event.accept(Qt.CopyAction);
        }

        Rectangle {
            anchors.fill: parent
            anchors.margins: Kirigami.Units.largeSpacing
            visible: drop.containsDrag
            radius: Kirigami.Units.cornerRadius * 2
            color: Qt.alpha(Kirigami.Theme.highlightColor, 0.12)
            border.width: 2
            border.color: Kirigami.Theme.highlightColor
            Kirigami.PlaceholderMessage {
                anchors.centerIn: parent
                width: parent.width - Kirigami.Units.gridUnit * 4
                icon.name: "mail-attachment"
                text: L10n.i18nc("@info:placeholder", "Drop files to attach them")
            }
        }
    }

    // Messages dragged from ANOTHER group's chat (`MessageDragProxy`) stage a forward into this
    // chat's composer: the card shows there, Enter sends it, its X takes it back. A drag from this chat's own
    // pane is not taken. The chat becomes the active one and its composer gets the keyboard.
    DropArea {
        id: forwardDrop
        objectName: "forwardDrop"

        anchors.fill: parent
        enabled: page.open && !composer.blocked && !composer.editing
        keys: ["kourier/messages"]
        onEntered: drag => {
            const from = drag.source as MessageDragProxy;
            drag.accepted = from !== null && from.fromPane !== page.slot && from.messages.length > 0;
        }
        onDropped: drop => {
            const from = drop.source as MessageDragProxy;
            if (from === null || from.fromPane === page.slot) {
                return;
            }
            const count = from.messages.length;
            if (!page.composerModel.stageForward(page.chatModel.conversationId, from.fromConversation, from.messages)) {
                page.forwardRefused(count, page.chatModel.title);
                return;
            }
            drop.accept(Qt.CopyAction);
            if (from.fromModel !== null && from.fromModel.selecting) {
                from.fromModel.selectClear();
            }
            App.layout.focus(page.groupId);
            Qt.callLater(() => composer.focusInput());
        }

        Rectangle {
            anchors.fill: parent
            anchors.margins: Kirigami.Units.largeSpacing
            visible: forwardDrop.containsDrag
            radius: Kirigami.Units.cornerRadius * 2
            color: Qt.alpha(Kirigami.Theme.highlightColor, 0.12)
            border.width: 2
            border.color: Kirigami.Theme.highlightColor
            Kirigami.PlaceholderMessage {
                anchors.centerIn: parent
                width: parent.width - Kirigami.Units.gridUnit * 4
                icon.name: Icons.forward
                text: (forwardDrop.drag.source as MessageDragProxy)?.messages.length > 1 ? L10n.i18nc("@info:placeholder", "Drop the messages to forward them to this chat") : L10n.i18nc("@info:placeholder", "Drop the message to forward it to this chat")
            }
        }
    }
    // A drop of `count` messages that this chat (titled `chat`) could not take: the forward could not be staged.
    signal forwardRefused(int count, string chat)

    footer: Composer {
        id: composer
        chatModel: page.chatModel
        composerModel: page.composerModel
        active: page.focused
        visible: page.open
        // The note "Already sent" -> Delete for Everyone: the question of the message menu. The
        // note goes once the question is up (a row that is not on screen keeps the note).
        onDeleteNoteRequested: message => {
            if (timelineView.deleteFor(message)) {
                page.composerModel.clearNotice();
            }
        }
    }
}
