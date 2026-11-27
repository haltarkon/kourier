pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The content of the window's ONE Search tab (L8b, design §3: [Q10] "Side area + Open in Tab"): the message search with room
// for longer lines. While the tab exists it OWNS the window's one search (`App.searchResults` is the same model the side area
// shows): the field, the chip of a one-chat search, `.*` and Match Case, Save as Filter, the index line and the hits, one row
// per hit with up to three lines of the snippet. The window (`SearchTab`) makes it once and puts it into the page area of the
// group that shows the tab. Every function is short on purpose (qmllint).
Item {
    id: panel

    // The tab sets the View colour set itself: an item placed into a group's host inherits the Window set (a grey page).
    Kirigami.Theme.colorSet: Kirigami.Theme.View
    Kirigami.Theme.inherit: false
    objectName: "searchPanel"

    // The chat the chip names (0: every chat), kept as it was when the one-chat search began.
    property real chat: 0
    property string chipTitle: ""
    property string chipAvatar: ""
    property bool chipSelf: false
    // `.*` and `Aa` (the pattern and case of the search; not saved).
    property bool regexOn: false
    property bool matchCase: false
    // The text (trimmed) the last search was asked for.
    property string askedText: ""
    // The text of the field and the problem the pattern has (the viewmodel's words).
    readonly property string syntaxError: panel.regexOn ? App.filters.checkPattern(field.text) : ""
    readonly property string regexError: panel.syntaxError !== "" ? panel.syntaxError : (panel.regexOn ? App.searchResults.refusal : "")
    readonly property bool canSaveFilter: panel.regexOn && field.text.trim() !== "" && panel.regexError === ""
    readonly property alias field: field
    readonly property alias hits: hits
    readonly property alias regexButton: regexButton
    readonly property alias matchCaseButton: matchCaseButton
    readonly property alias saveFilterButton: saveFilterButton
    readonly property alias saveFilterDialog: saveFilterDialog
    readonly property alias chip: chip
    // The text width cap of the column (about 60 grid units, centred).
    readonly property real cap: Kirigami.Units.gridUnit * 60
    readonly property string indexLine: L10n.i18nc("@info:status, %1 how many percent of the old messages are indexed", "Older messages are still being prepared for search (%1)", L10n.i18nc("@item:intext, %1 a percentage number", "%1%", App.searchResults.indexPercent))
    // The answered search found nothing (not capped: a search that stopped early may have missed hits).
    readonly property bool noResults: panel.askedText !== "" && panel.askedText === field.text.trim() && App.searchResults.active && App.searchResults.answered && App.searchResults.count === 0

    // A hit was chosen (a click, Return): the window opens its chat at the message.
    signal hitPicked(real id, real message)

    function focusField(): void {
        field.forceActiveFocus(Qt.TabFocusReason);
        field.selectAll();
    }

    // Asks the core for the field's text in the mode the toggles say (a pattern keeps its spaces; words are trimmed).
    function run(): void {
        const text = field.text.trim();
        if (text === "") {
            return;
        }
        if (panel.syntaxError !== "") {
            App.closeSearch();
            return;
        }
        // (Another text: no hit of the last answer stays current. The same text asked again keeps it.)
        if (text !== panel.askedText) {
            hits.currentIndex = -1;
        }
        panel.askedText = text;
        App.layout.setSearchQuery(text);
        App.searchMessages(panel.regexOn ? field.text : text, panel.chat);
    }

    // The toggles changed: the core asks in the new mode and a search that runs starts again.
    function modeChanged(): void {
        App.setTabSearchMode(panel.regexOn, panel.matchCase);
        delay.stop();
        hits.currentIndex = -1;
        panel.run();
    }

    // The search comes over from the side area (or is asked again for a new text), and runs at once.
    function adopt(text: string, chatId: real, title: string, avatar: string, self: bool, regex: bool, match: bool): void {
        const changed = chatId !== panel.chat || regex !== panel.regexOn || match !== panel.matchCase;
        panel.chat = chatId;
        panel.chipTitle = title;
        panel.chipAvatar = avatar;
        panel.chipSelf = self;
        panel.regexOn = regex;
        panel.matchCase = match;
        App.setTabSearchMode(regex, match);
        field.text = text;
        // (After the text: its change starts the typing delay, and this search runs now, once.)
        delay.stop();
        if (changed) {
            hits.currentIndex = -1;
        }
        panel.run();
    }

    // The tab is gone: nothing of the search stays (the side field is not given the last query).
    function reset(): void {
        delay.stop();
        panel.chat = 0;
        panel.regexOn = false;
        panel.matchCase = false;
        panel.askedText = "";
        field.text = "";
        App.closeSearch();
        App.setTabSearchMode(false, false);
    }

    // The chip's X and Backspace in the empty field: every chat is searched with the same text.
    function removeChip(): void {
        panel.chat = 0;
        delay.stop();
        panel.run();
        if (field.text.trim() === "") {
            App.closeSearch();
        }
        field.forceActiveFocus();
    }

    // Escape in the field: it is emptied and the search ends. True when there was something to end.
    function endSearch(): bool {
        if (field.text === "" && panel.chat === 0) {
            return false;
        }
        delay.stop();
        panel.chat = 0;
        panel.askedText = "";
        field.text = "";
        App.closeSearch();
        return true;
    }

    // The row at `index` takes the keyboard and comes into view.
    function focusHit(index: int): bool {
        if (index < 0 || index >= hits.count) {
            return false;
        }
        hits.currentIndex = index;
        hits.forceActiveFocus(Qt.TabFocusReason);
        hits.positionViewAtIndex(index, ListView.Contain);
        return true;
    }

    // The keyboard goes back to the hit it was on (one was picked or walked to). False when there is none.
    function focusCurrent(): bool {
        return hits.currentIndex >= 0 && panel.focusHit(hits.currentIndex);
    }

    // The hit at `index` is chosen: its chat opens at the message; this tab stays as it is (its current hit too).
    function pick(index: int): void {
        const row = hits.itemAtIndex(index) as SearchResultDelegate;
        if (row !== null) {
            hits.currentIndex = index;
            panel.hitPicked(row.conversationId, row.message);
        }
    }

    // The keys of the hit list: Up and Down, Page Up and Page Down, Home and End, Return; true when the key was one.
    function hitKey(event: var): bool {
        if (event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier | Qt.ShiftModifier)) {
            return false;
        }
        const page = Math.max(1, Math.floor(hits.height / (Kirigami.Units.gridUnit * 5)) - 1);
        const at = hits.currentIndex;
        switch (event.key) {
        case Qt.Key_Down:
            return panel.focusHit(Math.min(hits.count - 1, at + 1)) || true;
        case Qt.Key_Up:
            return at <= 0 ? panel.upFromFirst() : panel.focusHit(at - 1);
        case Qt.Key_PageDown:
            return panel.focusHit(Math.min(hits.count - 1, at + page));
        case Qt.Key_PageUp:
            return panel.focusHit(Math.max(0, at - page));
        case Qt.Key_Home:
            return panel.focusHit(0);
        case Qt.Key_End:
            return panel.focusHit(hits.count - 1);
        case Qt.Key_Return:
        case Qt.Key_Enter:
            panel.pick(at);
            return true;
        case Qt.Key_Escape:
            panel.upFromFirst();
            return true;
        }
        return false;
    }

    // Up from the first hit (and Escape on a hit): the keyboard goes back to the field.
    function upFromFirst(): bool {
        field.forceActiveFocus(Qt.BacktabFocusReason);
        return true;
    }

    // The next page of hits once the end of the list is near (one request at a time).
    function moreHitsSoon(): void {
        const r = App.searchResults;
        if (!r.active || !r.more || r.loading) {
            return;
        }
        if (hits.contentY + hits.height >= hits.originY + hits.contentHeight - Kirigami.Units.gridUnit * 10) {
            App.moreSearch();
        }
    }

    // One announcement for each answered text: how many messages it found.
    function announceAnswer(): void {
        const r = App.searchResults;
        if (r.answered && r.count > 0) {
            panel.Accessible.announce(L10n.i18ncp("@info accessible, %1 how many", "%1 message found", "%1 messages found", r.count), Accessible.Polite);
        }
    }
    Connections {
        target: App.searchResults
        function onAnsweredChanged(): void {
            panel.announceAnswer();
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Kirigami.Theme.backgroundColor
    }

    FilterDialog {
        id: saveFilterDialog

        objectName: "saveFilterDialog"
        parent: QQC2.Overlay.overlay
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.smallSpacing

        // The field line: the chip (a one-chat search) before the field, then `.*` and `Aa`.
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            Layout.fillWidth: true
            Layout.maximumWidth: panel.cap
            Layout.alignment: Qt.AlignHCenter

            SearchTabChip {
                id: chip

                visible: panel.chat !== 0
                title: panel.chipTitle
                avatar: panel.chipAvatar
                self: panel.chipSelf
                Layout.preferredHeight: field.implicitHeight
                Layout.maximumWidth: panel.width * 0.4
                onRemoveAsked: panel.removeChip()
            }
            Kirigami.SearchField {
                id: field

                objectName: "searchTabField"
                placeholderText: panel.regexOn ? L10n.i18nc("@info:placeholder", "Search by regular expression") : L10n.i18nc("@info:placeholder", "Search")
                // (The window's Find key is the side field's: no second one here.)
                focusSequences: []
                autoAccept: false
                Accessible.name: L10n.i18nc("@info accessible", "Search messages")
                Layout.fillWidth: true
                onTextChanged: {
                    if (text.trim() === "") {
                        delay.stop();
                        App.closeSearch();
                        App.layout.setSearchQuery("");
                    } else {
                        delay.restart();
                    }
                }
                Keys.onDownPressed: event => {
                    event.accepted = hits.count > 0 && panel.focusHit(Math.max(0, hits.currentIndex));
                }
                Keys.onEscapePressed: event => {
                    event.accepted = panel.endSearch();
                }
                Keys.onPressed: event => {
                    if (event.key === Qt.Key_Backspace && field.text === "" && panel.chat !== 0) {
                        panel.removeChip();
                        event.accepted = true;
                    }
                }

                Timer {
                    id: delay

                    interval: 200
                    onTriggered: panel.run()
                }
            }
            QQC2.ToolButton {
                id: regexButton

                objectName: "tab-search-regex"
                checkable: true
                checked: panel.regexOn
                text: ".*"
                font: Kirigami.Theme.fixedWidthFont
                Accessible.name: L10n.i18nc("@info accessible", "Regular Expression")
                Accessible.description: L10n.i18nc("@info accessible", "Search messages by a regular expression")
                QQC2.ToolTip.visible: regexButton.hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                QQC2.ToolTip.text: L10n.i18nc("@info:tooltip", "Regular Expression")
                onToggled: {
                    panel.regexOn = regexButton.checked;
                    panel.modeChanged();
                }
            }
            QQC2.ToolButton {
                id: matchCaseButton

                objectName: "tab-search-match-case"
                checkable: true
                checked: panel.matchCase
                enabled: panel.regexOn
                text: "Aa"
                Accessible.name: L10n.i18nc("@info accessible", "Match Case")
                QQC2.ToolTip.visible: matchCaseButton.hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                QQC2.ToolTip.text: panel.regexOn ? L10n.i18nc("@info:tooltip", "Match Case") : L10n.i18nc("@info:tooltip", "Match Case (turn on Regular Expression first)")
                onToggled: {
                    panel.matchCase = matchCaseButton.checked;
                    panel.modeChanged();
                }
            }
        }

        // The pattern's problem and where; "Save as Filter" for a valid one.
        QQC2.Label {
            objectName: "tab-search-regex-error"
            visible: panel.regexError !== ""
            text: panel.regexError
            textFormat: Text.PlainText
            wrapMode: Text.WordWrap
            color: Style.readable(Kirigami.Theme.negativeTextColor, Kirigami.Theme.backgroundColor)
            Accessible.role: Accessible.StaticText
            Accessible.name: panel.regexError
            Layout.fillWidth: true
            Layout.maximumWidth: panel.cap
            Layout.alignment: Qt.AlignHCenter
        }
        QQC2.Button {
            id: saveFilterButton

            objectName: "tab-search-save-filter"
            visible: panel.canSaveFilter
            text: L10n.i18nc("@action:button", "Save as Filter")
            icon.name: "view-filter"
            Accessible.name: text
            // (At the right edge of the capped column.)
            Layout.alignment: Qt.AlignRight
            Layout.rightMargin: Math.max(0, (panel.width - Kirigami.Units.largeSpacing * 2 - panel.cap) / 2)
            onClicked: saveFilterDialog.openWith({
                "name": App.filters.nameFromPattern(field.text),
                "text": field.text,
                "matchCase": panel.matchCase
            })
        }
        // The index still fills: older messages may add hits later (the line goes by itself).
        QQC2.Label {
            objectName: "tab-search-index-line"
            visible: App.searchResults.active && !App.searchResults.indexReady
            text: panel.indexLine
            textFormat: Text.PlainText
            wrapMode: Text.WordWrap
            color: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
            Accessible.role: Accessible.StaticText
            Accessible.name: text
            Layout.fillWidth: true
            Layout.maximumWidth: panel.cap
            Layout.alignment: Qt.AlignHCenter
        }

        ListView {
            id: hits

            objectName: "searchTabHits"
            model: App.searchResults
            clip: true
            currentIndex: -1
            keyNavigationEnabled: false
            activeFocusOnTab: true
            boundsBehavior: Flickable.StopAtBounds
            Layout.fillWidth: true
            Layout.fillHeight: true
            Accessible.role: Accessible.List
            Accessible.name: L10n.i18nc("@info accessible, the hits of a search in the messages", "Messages")
            QQC2.ScrollBar.vertical: QQC2.ScrollBar {}
            Keys.onPressed: event => {
                event.accepted = panel.hitKey(event);
            }
            onContentYChanged: Qt.callLater(panel.moreHitsSoon)
            onContentHeightChanged: Qt.callLater(panel.moreHitsSoon)

            delegate: SearchResultDelegate {
                id: hit

                x: Math.max(0, (hits.width - width) / 2)
                width: Math.min(hits.width - Kirigami.Units.largeSpacing, panel.cap)
                oneChat: panel.chat !== 0
                snippetLines: 3
                current: hit.index === hits.currentIndex && hits.activeFocus
                onClicked: panel.pick(hit.index)
            }

            QQC2.Label {
                objectName: "tab-search-empty"
                visible: panel.noResults
                anchors.centerIn: parent
                text: L10n.i18nc("@info:placeholder, %1 what was searched for", "No results for “%1”", Style.plain(panel.askedText))
                textFormat: Text.PlainText
                wrapMode: Text.WordWrap
                width: parent.width - Kirigami.Units.gridUnit * 2
                horizontalAlignment: Text.AlignHCenter
                color: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                Accessible.role: Accessible.StaticText
                Accessible.name: text
            }
        }
    }
}
