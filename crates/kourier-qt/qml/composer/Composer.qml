pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The composer: the reply or edit banner, the list of files waiting to be sent, attach, text
// area (Enter sends, Shift+Enter is a newline; pasting files or an image attaches them), emoji
// and send buttons; disabled with the reason when the conversation cannot be written to. With
// files waiting the text is their caption.
//
// Files: any number, of any kinds, added in one go from the picker, a drop or a paste. Kourier
// has no limit of its own here; what the network makes of the selection is shown instead: how
// many messages it becomes (the number beside each file, the line above the list) and which
// files it cannot take (marked with the reason; they stay behind and hold nothing back). The
// list is a model view, so hundreds of files cost what is on screen. Attaching follows the
// conversation's features: no button when the network takes no files at all. Like the text,
// the files stay with their chat: looking at another chat and coming back finds them waiting.
// A picture or a video can be sent as the file it is (the button in its row, or Space): not
// re-encoded, not in an album. A file of a type that some apps of the network will not save
// says so in its row, and is sent like any other.
//
// A folder (dropped, pasted, or picked with "Folder…" from the attach button's menu) is not a
// file and is never marked as one that cannot go. It stands in the list where it was given
// while Kourier counts what it holds, then a dialog asks (FolderQuestionDialog): add the files
// inside, or send them as one .zip. Its row says where it stands (counting, packing with a
// bar); removing the row stops the work. The files around it are sent as usual meanwhile.
//
// Edit mode: the banner says what is edited, the text area holds the message's text (or its
// caption), Enter saves it and what was typed before comes back afterwards. Up in an empty
// composer edits the newest own message that can still be edited; Escape leaves edit mode, or
// drops the reply.
QQC2.ToolBar {
    id: root
    required property TimelineModel chatModel
    required property ComposerController composerModel

    // The note "Already sent" offers Delete for Everyone for `message`: the page asks the
    // delete question for that row (the same dialog as the message menu's).
    signal deleteNoteRequested(real message)

    // Room kept free on the trailing side (the chat page's details panel stands there).
    property real rightReserved: 0
    // Whether the composer is in the active pane: `App.noticeMessage()` reads the active one's notice.
    property bool active: true

    readonly property bool replying: root.composerModel.replyToId > 0
    readonly property bool editing: root.composerModel.editId > 0
    readonly property bool blocked: root.chatModel.cannotSend !== ""
    // The selection mode is on: the bar takes the composer's place. The composer stays alive, only
    // its content is hidden: the draft, the typing state and the restore logic keep running.
    readonly property bool selecting: root.chatModel.selecting
    // Where the keyboard enters the composer: the attach button, else the text.
    readonly property Item firstStop: attachButton.visible ? attachButton : area
    readonly property string kinds: root.chatModel.attachKinds
    readonly property bool canAttach: root.kinds !== ""
    readonly property bool hasFiles: root.composerModel.attachmentCount > 0
    // The conversation whose text the area holds (drafts are saved when it changes).
    property real conversation: 0
    // Set while the text is replaced programmatically (no typing notifications).
    property bool restoring: false
    // What the text area held when an edit began; it comes back when the edit ends.
    property string stash: ""
    // Something can be sent: a text, files the network takes, or an edit (a caption may be
    // emptied).
    // A forward is staged and not on its way: Send takes it, with the text as its comment (also an empty one).
    readonly property bool forwarding: forwardCard.standing && forwardCard.staged.waiting !== true
    readonly property alias forwardCard: forwardCard
    readonly property bool canSend: root.editing ? (area.text.trim().length > 0 || root.composerModel.editCaption) : (area.text.trim().length > 0 || root.composerModel.sendableCount > 0 || root.forwarding)
    // The list of waiting files (tests drive it).
    readonly property alias fileList: strip

    // What the text area holds.
    readonly property alias text: area.text
    // The text area itself (tests read its focus).
    readonly property alias textArea: area
    // The emoji picker, created when it is first asked for.
    property EmojiPopup emojiPopup: null

    // The picker (search, Favorites and groups) exists once asked for. A search text given opens
    // it on that search (the fixture pages).
    function toggleEmoji(search: string): void {
        if (root.emojiPopup === null) {
            root.emojiPopup = emojiComponent.createObject(emojiButton) as EmojiPopup;
        }
        if (root.emojiPopup.visible && !search) {
            root.emojiPopup.close();
        } else {
            root.emojiPopup.open();
            if (search) {
                root.emojiPopup.grid.searchField.text = search;
            }
        }
        emojiButton.checked = Qt.binding(() => root.emojiPopup !== null && root.emojiPopup.visible);
    }
    // A text this long may be more than one message of the chat carries: with files waiting
    // it is handed to the plan when it rests (in characters; four bytes each at most, and no
    // network's messages are that short).
    readonly property int captionWorthTelling: 500
    // The plan was told a long caption: it is told again when the text shrinks.
    property bool captionTold: false
    // The question about folders that wait in the list, while it is asked (tests drive it).
    property FolderQuestionDialog folderDialog: null
    // The question about files that would leave with where they were taken, while it shows
    // (tests drive it).
    property LocationQuestionDialog locationDialog: null
    // The attach button's menu (tests drive it).
    readonly property alias attachMenu: attachMenu

    // The question shows while there is one, and goes when it is answered (or when the chat
    // it is about is no longer the open one: it comes back with that chat). A dialog that is
    // told to go is let go of at once: it closes in its own time (a transition), and a new
    // question that comes meanwhile gets a dialog of its own.
    function syncFolderDialog(): void {
        if (root.composerModel.folderAsking && root.folderDialog === null && !root.blocked) {
            root.folderDialog = folderComponent.createObject(root) as FolderQuestionDialog;
            root.folderDialog?.open();
        } else if (!root.composerModel.folderAsking && root.folderDialog !== null) {
            const answered = root.folderDialog;
            root.folderDialog = null;
            answered.close();
        }
    }

    // The location question shows while Send asks it, and goes when it is answered or no
    // longer stands (another chat, nothing left to ask). Closed without an answer (Escape,
    // the close button, a click outside) it is dismissed: nothing is sent, nothing held,
    // nothing remembered, the files and the text stay; the next Send asks again about what
    // stands then, with the text of that press.
    function syncLocationDialog(): void {
        if (root.composerModel.locationAsking && root.locationDialog === null && !root.blocked) {
            root.locationDialog = locationComponent.createObject(root) as LocationQuestionDialog;
            root.locationDialog?.open();
        } else if (!root.composerModel.locationAsking && root.locationDialog !== null) {
            const answered = root.locationDialog;
            root.locationDialog = null;
            answered.close();
            root.focusAfterQuestion();
        }
    }

    // The question ended (an answer, by key or by click, or it no longer stands) and the
    // composer is still shown: the keyboard goes back to the text area, as after Escape
    // (UR7; "Send with Location" left it nowhere). Not while another question is open.
    function focusAfterQuestion(): void {
        if (root.visible && !root.blocked && root.locationDialog === null && root.folderDialog === null) {
            area.forceActiveFocus();
        }
    }

    // The answer to the location question: the composer sends what the answer says, the text
    // of the press that asked. "Remember my choice" becomes the setting only AFTER an answer
    // that applied (a stale one, because the files changed while the question was open, did
    // nothing and the question comes again: nothing is remembered then), through Settings
    // (its one owner, so the Settings page shows it): 1 always send, 2 never send.
    function answerLocation(answer: string, remember: bool): void {
        if (!root.composerModel.locationAsking) {
            return;
        }
        const applied = root.composerModel.answerLocation(answer);
        if (applied && remember) {
            App.settings.locationFiles = answer === "send" ? 1 : 2;
        }
    }

    // The setting "Files with location data" as it is now: a change shows at once in the
    // list (the rows' notes, the counts), not only at the next change of the list.
    readonly property int locationPref: App.settings.locationFiles
    onLocationPrefChanged: root.composerModel.refreshLocationPref()

    // (A composer that could not be written to asks once it can again.)
    onBlockedChanged: {
        root.syncFolderDialog();
        root.syncLocationDialog();
    }

    // Opens the picker: for files, or for one folder.
    function pick(folder: bool): void {
        fileDialogLoader.setSource(Qt.resolvedUrl("AttachDialog.qml"), {
            "kinds": root.kinds,
            "folder": folder
        });
    }

    Component {
        id: folderComponent
        FolderQuestionDialog {
            id: asked
            composerModel: root.composerModel
            // Closed without an answer (Escape, the close button): the folders leave the
            // list, as with "Cancel".
            onClosed: {
                // Still the question's dialog: nobody answered, the user closed it.
                if (root.folderDialog === asked) {
                    root.folderDialog = null;
                    if (root.composerModel.folderAsking) {
                        root.composerModel.answerFolders("cancel");
                    }
                }
                asked.destroy();
            }
        }
    }

    Component {
        id: locationComponent
        LocationQuestionDialog {
            id: located
            composerModel: root.composerModel
            onAnswered: (answer, remember) => root.answerLocation(answer, remember)
            // Closed without an answer (Escape, the close button, a click outside): the
            // question is dismissed, with nothing sent, held or remembered. After an answer
            // the question no longer stands and this dialog is no longer the composer's.
            onClosed: {
                // Still the question's dialog: nobody answered, the user closed it.
                if (root.locationDialog === located) {
                    root.locationDialog = null;
                    if (root.composerModel.locationAsking) {
                        root.composerModel.answerLocation("dismiss");
                    }
                }
                located.destroy();
            }
        }
    }

    function tellCaption(): void {
        root.captionTold = area.length > root.captionWorthTelling;
        root.composerModel.setCaption(area.text);
    }

    onHasFilesChanged: {
        if (root.hasFiles && area.length > root.captionWorthTelling) {
            captionSettle.restart();
        }
    }

    Timer {
        id: captionSettle
        interval: 300
        onTriggered: root.tellCaption()
    }

    // The keyboard focus goes to the text area.
    function focusInput(): void {
        area.forceActiveFocus();
    }

    function setText(text: string): void {
        root.restoring = true;
        area.text = text;
        area.cursorPosition = area.length;
        root.restoring = false;
    }

    position: QQC2.ToolBar.Footer
    padding: Kirigami.Units.smallSpacing
    // `rightReserved` is the width of the side panel on the trailing edge. A padding does not
    // mirror, so the reserve goes on the physical side the panel stands on.
    leftPadding: Kirigami.Units.largeSpacing + (root.LayoutMirroring.enabled ? root.rightReserved : 0)
    rightPadding: Kirigami.Units.largeSpacing + (root.LayoutMirroring.enabled ? 0 : root.rightReserved)

    // Adds dropped or picked files (URLs) to the list, all of them in one call.
    function attach(urls: list<url>): void {
        const all = [];
        for (const u of urls) {
            all.push(u.toString());
        }
        root.composerModel.addFiles(all);
        area.forceActiveFocus();
    }

    function send(): void {
        typingStop.stop();
        if (!root.canSend) {
            return;
        }
        // A long caption is not re-told while the question about this press is open: the
        // text that goes is the one passed here.
        captionSettle.stop();
        // An edit that was saved gives the text area back what it held before (`editFinished`).
        const edit = root.editing;
        if (root.composerModel.send(root.chatModel.conversationId, area.text) && !edit) {
            root.restoring = true;
            area.clear();
            root.restoring = false;
            root.focusAfterQuestion();
        }
    }

    // Escape: leave edit mode, else drop the staged forward, else the reply. `false` when there was none.
    function cancel(): bool {
        if (root.editing) {
            root.composerModel.cancelEdit();
            return true;
        }
        if (forwardCard.standing && !root.blocked && !root.selecting) {
            root.composerModel.dropForward(root.openConversation);
            return true;
        }
        if (root.replying) {
            root.composerModel.cancelReply();
            return true;
        }
        return false;
    }

    // Saves what is typed as the draft of the conversation, without leaving it (the two chats of a split
    // swap places: each page must hand its text over before the other page's chat changes).
    function keepDraft(): void {
        root.composerModel.cancelEdit();
        if (root.conversation !== 0) {
            typingStop.stop();
            root.composerModel.setTyping(root.conversation, false);
            root.composerModel.saveDraft(root.conversation, area.text);
        }
    }

    // Leaving a conversation saves its draft; entering one restores its draft.
    function switchTo(id: real): void {
        // An edit ends with its conversation: the text typed before it is the draft to keep.
        root.composerModel.cancelEdit();
        if (root.conversation !== 0) {
            typingStop.stop();
            root.composerModel.setTyping(root.conversation, false);
            root.composerModel.saveDraft(root.conversation, area.text);
        }
        root.conversation = id;
        root.restoring = true;
        area.text = id !== 0 ? root.composerModel.draft(id) : "";
        area.cursorPosition = area.length;
        root.restoring = false;
        root.composerModel.clearNotice();
    }

    // The open conversation; a change saves the old draft and restores the new one.
    readonly property real openConversation: root.chatModel.conversationId
    onOpenConversationChanged: root.switchTo(root.openConversation)
    Component.onCompleted: {
        root.switchTo(root.openConversation);
        root.syncFolderDialog();
        root.syncLocationDialog();
    }

    Connections {
        target: root.composerModel
        function onFolderAskingChanged(): void {
            root.syncFolderDialog();
        }
        function onLocationAskingChanged(): void {
            root.syncLocationDialog();
        }
        // The answer to the location question sent the files and the text of that Send
        // (`send()` returned false when it asked): the text area is cleared now.
        function onSentFromQuestion(): void {
            root.restoring = true;
            area.clear();
            root.restoring = false;
        }
        function onDraftLoaded(conversation: real): void {
            if (conversation === root.conversation && area.text === "" && !root.editing) {
                root.setText(root.composerModel.draft(conversation));
            }
        }
        function onEditStarted(text: string): void {
            typingStop.stop();
            root.composerModel.setTyping(root.conversation, false);
            root.stash = area.text;
            root.setText(text);
            area.forceActiveFocus();
        }
        function onEditFinished(): void {
            root.setText(root.stash);
            root.stash = "";
        }
        function onReplyToIdChanged(): void {
            if (root.replying) {
                area.forceActiveFocus();
            }
        }
    }

    // "Stopped typing" after a pause.
    Timer {
        id: typingStop
        interval: 3000
        onTriggered: root.composerModel.setTyping(root.conversation, false)
    }

    function insert(text: string): void {
        area.insert(area.cursorPosition, text);
        area.forceActiveFocus();
    }

    contentItem: ColumnLayout {
        spacing: Kirigami.Units.smallSpacing

        // The staged forward (forward line F6).
        ForwardCard {
            id: forwardCard

            composerModel: root.composerModel
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.smallSpacing
            conversation: root.openConversation
            visible: forwardCard.standing && !root.blocked && !root.selecting
        }

        // What is being edited, or what the next message replies to.
        RowLayout {
            id: banner

            readonly property string title: {
                if (root.editing) {
                    return root.composerModel.editCaption ? L10n.i18nc("@info", "Edit Caption") : L10n.i18nc("@info", "Edit Message");
                }
                return L10n.i18nc("@info", "Reply to %1", root.composerModel.replyAuthor);
            }
            readonly property string snippet: {
                if (!root.editing) {
                    return root.composerModel.replyText;
                }
                return root.composerModel.editText !== "" ? root.composerModel.editText : L10n.i18nc("@info", "No caption yet");
            }
            readonly property color accent: Style.readable(Kirigami.Theme.highlightColor, Kirigami.Theme.backgroundColor)

            visible: (root.replying || root.editing) && !root.blocked && !root.selecting
            spacing: Kirigami.Units.largeSpacing
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.smallSpacing

            Rectangle {
                implicitWidth: 3
                Layout.fillHeight: true
                color: Kirigami.Theme.highlightColor
            }
            Kirigami.Icon {
                source: root.editing ? "document-edit" : Icons.reply
                implicitWidth: Kirigami.Units.iconSizes.smallMedium
                implicitHeight: Kirigami.Units.iconSizes.smallMedium
                color: banner.accent
                isMask: true
                Layout.alignment: Qt.AlignVCenter
            }
            ColumnLayout {
                spacing: 0
                Layout.fillWidth: true
                QQC2.Label {
                    text: banner.title
                    font: Style.styled(Kirigami.Theme.defaultFont, {
                        "weight": Font.DemiBold
                    })
                    color: banner.accent
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }
                RowLayout {
                    spacing: Kirigami.Units.smallSpacing
                    Layout.fillWidth: true
                    Kirigami.Icon {
                        visible: !root.editing && root.composerModel.replyIcon !== ""
                        source: root.composerModel.replyIcon
                        implicitWidth: Kirigami.Units.iconSizes.small
                        implicitHeight: Kirigami.Units.iconSizes.small
                        color: snippetLabel.color
                        isMask: true
                    }
                    QQC2.Label {
                        id: snippetLabel
                        text: banner.snippet
                        elide: Text.ElideRight
                        maximumLineCount: 1
                        textFormat: Text.PlainText
                        color: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                        Layout.fillWidth: true
                    }
                }
            }
            // The quoted picture.
            Image {
                id: replyThumb
                visible: !root.editing && root.composerModel.replyThumb !== "" && status !== Image.Error
                source: root.editing ? "" : root.composerModel.replyThumb
                asynchronous: true
                smooth: true
                fillMode: Image.PreserveAspectCrop
                clip: true
                sourceSize.width: Math.ceil(width)
                sourceSize.height: Math.ceil(height)
                Layout.preferredWidth: Math.round(Kirigami.Units.gridUnit * 2.2)
                Layout.preferredHeight: Math.round(Kirigami.Units.gridUnit * 2.2)
            }
            QQC2.ToolButton {
                icon.name: "dialog-close"
                text: root.editing ? L10n.i18nc("@action:button", "Cancel Edit") : L10n.i18nc("@action:button", "Cancel Reply")
                display: QQC2.AbstractButton.IconOnly
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.text: L10n.i18nc("@info:tooltip", "%1 (Esc)", text)
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                onClicked: root.cancel()
            }
        }

        // Files waiting to be sent: how they will go, then one row per file.
        ColumnLayout {
            id: files

            readonly property color quiet: Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
            readonly property color warn: Style.readable(Kirigami.Theme.neutralTextColor, Kirigami.Theme.backgroundColor)
            // A file's row: its name and the line of details under it. At least the usual
            // height, more when a larger font needs it.
            readonly property real rowHeight: Math.max(Math.round(Kirigami.Units.gridUnit * 2.5), Math.ceil(nameMetrics.height + detailMetrics.height) + Kirigami.Units.smallSpacing * 2)
            // The messages are numbered once there is more than one.
            readonly property bool split: root.composerModel.messageCount > 1

            // An edit changes the text of a message, never its files.
            visible: root.hasFiles && !root.blocked && !root.editing && !root.selecting
            spacing: Kirigami.Units.smallSpacing / 2
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.smallSpacing

            FontMetrics {
                id: nameMetrics
                font: Kirigami.Theme.defaultFont
            }
            FontMetrics {
                id: detailMetrics
                font: Kirigami.Theme.smallFont
            }

            RowLayout {
                spacing: Kirigami.Units.smallSpacing
                Layout.fillWidth: true

                Kirigami.Icon {
                    source: "mail-attachment"
                    implicitWidth: Kirigami.Units.iconSizes.small
                    implicitHeight: Kirigami.Units.iconSizes.small
                    color: files.quiet
                    isMask: true
                }
                // "7 files, 4 messages · 12.4 MB": Kourier's own words and numbers.
                QQC2.Label {
                    id: summaryLabel
                    objectName: "fileSummary"
                    text: root.composerModel.summary
                    font: Style.styled(Kirigami.Theme.defaultFont, {
                        "weight": Font.DemiBold
                    })
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                }
                // The core is still looking at the files.
                Spinner {
                    visible: !root.composerModel.planned
                    implicitWidth: Kirigami.Units.iconSizes.small
                    implicitHeight: Kirigami.Units.iconSizes.small
                }
                QQC2.ToolButton {
                    objectName: "clearFiles"
                    icon.name: "edit-clear-all"
                    text: L10n.i18nc("@action:button remove every file from the list", "Clear All")
                    display: root.width > Kirigami.Units.gridUnit * 24 ? QQC2.AbstractButton.TextBesideIcon : QQC2.AbstractButton.IconOnly
                    QQC2.ToolTip.visible: hovered && display === QQC2.AbstractButton.IconOnly
                    QQC2.ToolTip.text: text
                    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                    onClicked: root.composerModel.clearAttachments()
                }
            }

            // What needs saying about the selection: files that stay behind, a text that
            // goes first.
            RowLayout {
                visible: root.composerModel.hint !== ""
                spacing: Kirigami.Units.smallSpacing
                Layout.fillWidth: true

                Kirigami.Icon {
                    visible: root.composerModel.refusedCount > 0
                    source: "data-warning"
                    implicitWidth: Kirigami.Units.iconSizes.small
                    implicitHeight: Kirigami.Units.iconSizes.small
                    Layout.alignment: Qt.AlignTop
                }
                QQC2.Label {
                    objectName: "fileHint"
                    text: root.composerModel.hint
                    font: Kirigami.Theme.smallFont
                    color: root.composerModel.refusedCount > 0 ? files.warn : files.quiet
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                }
            }

            QQC2.ScrollView {
                id: fileScroll

                // What a row cut by an edge of the list fades into.
                readonly property color under: Kirigami.Theme.backgroundColor
                readonly property real barWidth: QQC2.ScrollBar.vertical && QQC2.ScrollBar.vertical.visible ? QQC2.ScrollBar.vertical.width : 0

                Layout.fillWidth: true
                // Up to four and a half rows: the half row says there is more.
                // A row whose location line takes two lines is taller (U2); the list grows by
                // that, other lists keep their height.
                Layout.preferredHeight: Math.min(Math.max(strip.contentHeight, strip.count * files.rowHeight), 4.5 * files.rowHeight)
                QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff

                ListView {
                    id: strip

                    model: root.composerModel.files
                    clip: true
                    spacing: 0
                    boundsBehavior: Flickable.StopAtBounds
                    // One tab stop for the whole list: Up and Down move, Delete removes.
                    activeFocusOnTab: true
                    keyNavigationEnabled: true
                    highlightFollowsCurrentItem: true
                    currentIndex: -1
                    Accessible.role: Accessible.List
                    Accessible.name: L10n.i18nc("@info accessible", "Files to send")

                    onActiveFocusChanged: {
                        if (strip.activeFocus && strip.currentIndex < 0 && strip.count > 0) {
                            strip.currentIndex = 0;
                        } else if (!strip.activeFocus) {
                            strip.currentIndex = -1;
                        }
                    }
                    Keys.onDeletePressed: strip.removeCurrent()
                    Keys.onPressed: event => {
                        if (event.key === Qt.Key_Backspace) {
                            strip.removeCurrent();
                            event.accepted = true;
                        }
                    }
                    // Space: a picture or a video goes as the file it is, or as a picture again.
                    Keys.onSpacePressed: {
                        const row = strip.currentItem as FileRowItem;
                        if (row !== null && row.canOriginal) {
                            root.composerModel.setOriginal(row.index, !row.original);
                        }
                    }
                    Keys.onEscapePressed: area.forceActiveFocus()

                    function removeCurrent(): void {
                        const at = strip.currentIndex;
                        if (at < 0) {
                            return;
                        }
                        root.composerModel.removeAttachment(at);
                        if (strip.count === 0) {
                            area.forceActiveFocus();
                        } else {
                            strip.currentIndex = Math.min(at, strip.count - 1);
                        }
                    }

                    delegate: FileRowItem {
                        id: fileRow

                        // What the second line says of a file that can go: its size, that
                        // it goes as the file it is, a note about its type.
                        readonly property string details: {
                            const parts = [];
                            if (fileRow.size !== "") {
                                parts.push(fileRow.size);
                            }
                            if (fileRow.original) {
                                parts.push(L10n.i18nc("@info a picture sent as the file it is", "original file"));
                            }
                            if (fileRow.note !== "") {
                                parts.push(fileRow.note);
                            }
                            return parts.join(" · ");
                        }

                        readonly property bool refused: fileRow.reason !== ""
                        readonly property bool current: fileRow.ListView.isCurrentItem && strip.activeFocus
                        // Kourier is at work on it: removing the row stops that.
                        readonly property bool working: fileRow.stage === "counting" || fileRow.stage === "listing" || fileRow.stage === "packing"

                        width: strip.width
                        // The usual height; a row whose location line wraps grows by its
                        // second line.
                        height: fileRow.located ? Math.max(files.rowHeight, Math.ceil(rowText.implicitHeight) + Kirigami.Units.smallSpacing * 2) : files.rowHeight

                        Accessible.role: Accessible.ListItem
                        Accessible.name: fileRow.name
                        Accessible.description: (fileRow.refused ? fileRow.reason : (fileRow.part > 0 && files.split ? L10n.i18nc("@info accessible, %1 details, %2 number", "%1, sent in message %2", fileRow.details, fileRow.part) : fileRow.details)) + (fileRow.canOriginal ? " " + L10n.i18nc("@info accessible", "Space changes whether it is sent as the original file.") : "")

                        Rectangle {
                            anchors.fill: parent
                            anchors.topMargin: 1
                            anchors.bottomMargin: 1
                            radius: Kirigami.Units.cornerRadius
                            color: Kirigami.Theme.highlightColor
                            opacity: fileRow.current ? 0.18 : (rowHover.hovered ? 0.08 : 0)
                        }
                        HoverHandler {
                            id: rowHover
                        }

                        // Which message the file travels in: its number at the first file
                        // of the message, a line down to the last one.
                        Item {
                            id: gutter
                            // (Anchored, not left at x = 0: the anchors of the row mirror, and
                            // an item that does not would leave them without a start.)
                            anchors.left: parent.left
                            visible: files.split || fileRow.refused
                            width: visible ? Math.round(Kirigami.Units.gridUnit * 1.5) : 0
                            height: parent.height

                            // The line that joins the files of one message. It also passes a
                            // file that stays behind between two of them, behind its mark.
                            Rectangle {
                                visible: fileRow.partThrough || (fileRow.part > 0 && !(fileRow.partFirst && fileRow.partLast))
                                width: 2
                                radius: 1
                                x: Math.round((parent.width - width) / 2)
                                y: !fileRow.partThrough && fileRow.partFirst ? parent.height / 2 : 0
                                height: !fileRow.partThrough && (fileRow.partFirst || fileRow.partLast) ? parent.height / 2 : parent.height
                                color: Kirigami.Theme.highlightColor
                                opacity: 0.55
                            }
                            Rectangle {
                                visible: fileRow.refused && fileRow.partThrough
                                anchors.centerIn: parent
                                width: Kirigami.Units.iconSizes.small + 4
                                height: width
                                radius: width / 2
                                color: fileScroll.under
                            }
                            Rectangle {
                                visible: fileRow.part > 0 && fileRow.partFirst
                                anchors.centerIn: parent
                                width: Math.max(height, partLabel.implicitWidth + Kirigami.Units.smallSpacing * 2)
                                height: Math.round(Kirigami.Units.gridUnit * 1.05)
                                radius: height / 2
                                color: Kirigami.ColorUtils.tintWithAlpha(Kirigami.Theme.backgroundColor, Kirigami.Theme.highlightColor, 0.3)
                                border.width: 1
                                border.color: Kirigami.Theme.highlightColor
                                QQC2.Label {
                                    id: partLabel
                                    anchors.centerIn: parent
                                    text: fileRow.part
                                    font: Kirigami.Theme.smallFont
                                    textFormat: Text.PlainText
                                }
                                HoverHandler {
                                    id: partHover
                                }
                                QQC2.ToolTip.visible: partHover.hovered
                                QQC2.ToolTip.text: L10n.i18nc("@info:tooltip, %1 number", "Sent in message %1", fileRow.part)
                                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                            }
                            Kirigami.Icon {
                                visible: fileRow.refused
                                anchors.centerIn: parent
                                width: Kirigami.Units.iconSizes.small
                                height: Kirigami.Units.iconSizes.small
                                source: "data-warning"
                            }
                        }

                        // The picture itself once the core has read that it is one, else the
                        // icon of the type.
                        Rectangle {
                            id: thumb
                            anchors.left: gutter.right
                            anchors.leftMargin: Kirigami.Units.smallSpacing
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.round(Kirigami.Units.gridUnit * 2)
                            height: width
                            radius: Kirigami.Units.cornerRadius
                            color: Kirigami.ColorUtils.linearInterpolation(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.08)
                            clip: true
                            opacity: fileRow.refused ? 0.55 : 1

                            Image {
                                id: picture
                                anchors.fill: parent
                                // (A video's frame that could not be made arrives as one
                                // clear pixel: the icon stays.)
                                visible: status === Image.Ready && implicitWidth > 1
                                source: fileRow.preview
                                asynchronous: true
                                smooth: true
                                fillMode: Image.PreserveAspectCrop
                                sourceSize.width: Math.ceil(width)
                                sourceSize.height: Math.ceil(height)
                            }
                            Kirigami.Icon {
                                anchors.centerIn: parent
                                visible: !picture.visible
                                width: Kirigami.Units.iconSizes.smallMedium
                                height: width
                                source: fileRow.icon
                            }
                            // A video's frame says it is one.
                            Loader {
                                anchors.centerIn: parent
                                active: picture.visible && fileRow.kind === "video"
                                sourceComponent: Rectangle {
                                    objectName: "clipBadge"
                                    implicitWidth: Kirigami.Units.iconSizes.small
                                    implicitHeight: implicitWidth
                                    radius: width / 2
                                    Kirigami.Theme.colorSet: Kirigami.Theme.Complementary
                                    Kirigami.Theme.inherit: false
                                    color: Qt.alpha(Kirigami.Theme.backgroundColor, Style.overlayOpacity)
                                    Kirigami.Icon {
                                        anchors.fill: parent
                                        anchors.margins: 2
                                        source: "media-playback-start"
                                    }
                                }
                            }
                            // The frame of a tile that shows an icon; a picture is its own edge
                            // (its square corners would stand out of a rounded frame).
                            Rectangle {
                                visible: !picture.visible
                                anchors.fill: parent
                                radius: parent.radius
                                color: "transparent"
                                border.width: 1
                                border.color: Style.frame(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, Kirigami.Theme.frameContrast)
                            }
                        }

                        Column {
                            id: rowText
                            anchors.left: thumb.right
                            anchors.leftMargin: Kirigami.Units.largeSpacing
                            anchors.right: originalButton.visible ? originalButton.left : (work.visible ? work.left : removeButton.left)
                            anchors.rightMargin: Kirigami.Units.smallSpacing
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 0

                            QQC2.Label {
                                width: parent.width
                                text: fileRow.name
                                elide: Text.ElideMiddle
                                textFormat: Text.PlainText
                                opacity: fileRow.refused ? 0.7 : 1
                            }
                            QQC2.Label {
                                id: detailsLabel
                                objectName: "fileDetails"
                                width: parent.width
                                // Why it cannot go; else how big it is and how it goes.
                                text: fileRow.refused ? fileRow.reason : fileRow.details
                                visible: text !== ""
                                font: Kirigami.Theme.smallFont
                                color: fileRow.refused ? files.warn : files.quiet
                                // Where the file was taken (the note, or why it is held or kept,
                                // which ends with the setting's name) wraps with NO line cap: the
                                // row's height follows its text, so the setting's name is never
                                // cut (UR1: Ukrainian at 14 pt needs more than three lines); any
                                // other line keeps one.
                                wrapMode: fileRow.located ? Text.Wrap : Text.NoWrap
                                maximumLineCount: fileRow.located ? undefined : 1
                                elide: Text.ElideRight
                                textFormat: Text.PlainText

                                // In a narrow window the line is cut (a note about the type
                                // is long): the pointer shows all of it.
                                HoverHandler {
                                    id: detailsHover
                                    enabled: detailsLabel.truncated
                                }
                                QQC2.ToolTip.visible: detailsHover.hovered && detailsLabel.truncated
                                QQC2.ToolTip.text: Style.plain(detailsLabel.text)
                                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                            }
                        }

                        // A folder Kourier is at work on: a bar while it is packed (how far
                        // is known), a spinner while it is counted or listed.
                        Item {
                            id: work
                            objectName: "folderWork"
                            anchors.right: removeButton.left
                            anchors.rightMargin: Kirigami.Units.smallSpacing
                            anchors.verticalCenter: parent.verticalCenter
                            visible: fileRow.working
                            width: fileRow.stage === "packing" ? Math.min(Kirigami.Units.gridUnit * 6, Math.round(fileRow.width * 0.22)) : Kirigami.Units.iconSizes.smallMedium
                            height: Kirigami.Units.iconSizes.smallMedium

                            QQC2.ProgressBar {
                                objectName: "folderProgress"
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                // (The style's bar has no height of its own while it is
                                // made invisible, and keeps none: it is given one.)
                                height: topInset + bottomInset + Math.round(Kirigami.Units.gridUnit / 3)
                                visible: fileRow.stage === "packing"
                                from: 0
                                to: 1
                                value: fileRow.progress
                            }
                            Spinner {
                                anchors.fill: parent
                                visible: fileRow.working && fileRow.stage !== "packing"
                            }
                        }

                        // A picture or a video: as what it is (shown and scaled by the
                        // receivers' apps), or as the file it is.
                        QQC2.ToolButton {
                            id: originalButton
                            objectName: "originalButton"
                            anchors.right: removeButton.left
                            anchors.verticalCenter: parent.verticalCenter
                            visible: fileRow.canOriginal
                            focusPolicy: Qt.NoFocus
                            checkable: true
                            checked: fileRow.original
                            opacity: fileRow.original || rowHover.hovered || fileRow.current ? 1 : 0.55
                            icon.name: "document-export"
                            icon.width: Kirigami.Units.iconSizes.small
                            icon.height: Kirigami.Units.iconSizes.small
                            text: L10n.i18nc("@action:button, %1 file name", "Send %1 as original file", fileRow.name)
                            display: QQC2.AbstractButton.IconOnly
                            QQC2.ToolTip.visible: hovered
                            QQC2.ToolTip.text: fileRow.original ? (fileRow.kind === "video" ? L10n.i18nc("@info:tooltip", "Sent as the original file, with any location and device data it holds. Click to send it as a video again.") : L10n.i18nc("@info:tooltip", "Sent as the original file, with any location and device data it holds. Click to send it as a picture again.")) : L10n.i18nc("@info:tooltip", "Send as original file: unchanged, with any location and device data it holds, shown as a file and not in an album")
                            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                            onClicked: {
                                root.composerModel.setOriginal(fileRow.index, !fileRow.original);
                                // The mark follows what the list holds, not the click.
                                originalButton.checked = Qt.binding(() => fileRow.original);
                            }
                        }

                        QQC2.ToolButton {
                            id: removeButton
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            // The list is one tab stop; Delete removes the current row.
                            focusPolicy: Qt.NoFocus
                            // Quiet until the pointer is on the row: hundreds of them stand
                            // side by side.
                            opacity: rowHover.hovered || fileRow.current ? 1 : 0.55
                            icon.name: "dialog-close"
                            icon.width: Kirigami.Units.iconSizes.small
                            icon.height: Kirigami.Units.iconSizes.small
                            text: L10n.i18nc("@action:button, %1 file name", "Remove %1", fileRow.name)
                            display: QQC2.AbstractButton.IconOnly
                            QQC2.ToolTip.visible: hovered
                            // (Taking a folder out of the list stops the work on it.)
                            QQC2.ToolTip.text: fileRow.working ? L10n.i18nc("@action:button stop packing a folder and take it out of the list", "Stop and Remove") : L10n.i18nc("@action:button", "Remove")
                            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                            onClicked: root.composerModel.removeAttachment(fileRow.index)
                        }
                    }
                }

                // A row cut by the lower edge fades out instead of ending in a hard line:
                // there is more below (and, once scrolled, above). After the list, with
                // the scroll view as parent: what is declared inside a ScrollView goes into
                // its content otherwise.
                Rectangle {
                    objectName: "fileFadeBottom"
                    parent: fileScroll
                    z: 1
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.rightMargin: fileScroll.barWidth
                    height: Math.round(files.rowHeight * 0.6)
                    visible: strip.contentHeight > strip.height + 1 && !strip.atYEnd
                    gradient: Gradient {
                        GradientStop {
                            position: 0
                            color: Qt.alpha(fileScroll.under, 0)
                        }
                        GradientStop {
                            position: 1
                            color: fileScroll.under
                        }
                    }
                }
                Rectangle {
                    objectName: "fileFadeTop"
                    parent: fileScroll
                    z: 1
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.rightMargin: fileScroll.barWidth
                    height: Math.round(files.rowHeight * 0.4)
                    visible: strip.contentHeight > strip.height + 1 && !strip.atYBeginning
                    gradient: Gradient {
                        GradientStop {
                            position: 0
                            color: fileScroll.under
                        }
                        GradientStop {
                            position: 1
                            color: Qt.alpha(fileScroll.under, 0)
                        }
                    }
                }
            }
        }

        // A send the core is still copying and encrypting: its messages show once all of it
        // is stored.
        RowLayout {
            visible: root.composerModel.preparing > 0 && !root.blocked && !root.selecting
            spacing: Kirigami.Units.smallSpacing
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.smallSpacing

            Spinner {
                implicitWidth: Kirigami.Units.iconSizes.small
                implicitHeight: Kirigami.Units.iconSizes.small
            }
            QQC2.Label {
                objectName: "preparingFiles"
                // The core says how far it is: "Preparing 40 files to send… 12 copied".
                text: root.composerModel.preparing > 1 && root.composerModel.preparingDone > 0 ? L10n.i18ncp("@info, %1 how many, %2 how many of them are copied", "Preparing %1 file to send… %2 copied", "Preparing %1 files to send… %2 copied", root.composerModel.preparing, root.composerModel.preparingDone) : L10n.i18ncp("@info, %1 how many", "Preparing %1 file to send…", "Preparing %1 files to send…", root.composerModel.preparing)
                font: Kirigami.Theme.smallFont
                color: files.quiet
                elide: Text.ElideRight
                textFormat: Text.PlainText
                Layout.fillWidth: true
            }
            QQC2.ProgressBar {
                objectName: "preparingProgress"
                visible: root.composerModel.preparing > 1
                from: 0
                to: Math.max(1, root.composerModel.preparing)
                value: root.composerModel.preparingDone
                Layout.preferredWidth: Kirigami.Units.gridUnit * 6
                // (As for a folder's bar below: the style's bar has no height of its own
                // while it is made invisible, and keeps none.)
                Layout.preferredHeight: topInset + bottomInset + Math.round(Kirigami.Units.gridUnit / 3)
            }
        }

        Kirigami.InlineMessage {
            visible: (root.blocked || root.composerModel.error !== "") && !root.selecting
            type: root.blocked ? Kirigami.MessageType.Information : Kirigami.MessageType.Error
            text: Style.plain(root.blocked ? root.chatModel.cannotSend : root.composerModel.error)
            Layout.fillWidth: true
        }

        // A small notice from the core, e.g. that sending is not available yet.
        Kirigami.InlineMessage {
            visible: !root.blocked && root.composerModel.notice !== "" && !root.selecting
            type: Kirigami.MessageType.Information
            text: Style.plain(root.composerModel.notice)
            Layout.fillWidth: true
            actions: [
                // "Already sent": the X came after the message went out. The core has recorded
                // it as sent by now, so deleting it for everyone works. The action asks the
                // SAME question as the message menu's (the page opens the delete dialog of
                // that row), never deletes at once. It rides on its own note only:
                // `App.noticeMessage()` is 0 while the composer shows another notice.
                Kirigami.Action {
                    icon.name: "edit-delete"
                    text: L10n.i18nc("@action:button", "Delete for Everyone")
                    visible: root.active && root.composerModel.notice !== "" && App.noticeMessage() !== 0
                    enabled: visible
                    onTriggered: root.deleteNoteRequested(App.noticeMessage())
                },
                Kirigami.Action {
                    icon.name: "dialog-close"
                    text: L10n.i18nc("@action:button", "Dismiss")
                    displayHint: Kirigami.DisplayHint.IconOnly
                    onTriggered: root.composerModel.clearNotice()
                }
            ]
        }

        SelectionBar {
            id: selectionBar
            chatModel: root.chatModel

            objectName: "selectionBar"
            visible: root.selecting
            Layout.fillWidth: true
        }

        RowLayout {
            visible: !root.blocked && !root.selecting
            spacing: Kirigami.Units.smallSpacing
            Layout.fillWidth: true

            // Attach: files, or a folder (one picker cannot offer both at once).
            QQC2.ToolButton {
                id: attachButton
                objectName: "attachButton"
                visible: root.canAttach && !root.editing
                icon.name: "mail-attachment"
                text: L10n.i18nc("@action:button", "Attach")
                display: QQC2.AbstractButton.IconOnly
                down: pressed || attachMenu.visible
                Accessible.role: Accessible.ButtonMenu
                QQC2.ToolTip.visible: hovered && !attachMenu.visible
                QQC2.ToolTip.text: L10n.i18nc("@info:tooltip", "Attach files or a folder")
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                Layout.alignment: Qt.AlignBottom
                onClicked: {
                    if (attachMenu.visible) {
                        attachMenu.close();
                    } else {
                        // Above the button: the composer is at the window's lower edge.
                        attachMenu.popup(attachButton, 0, -attachMenu.implicitHeight);
                    }
                }

                // Made with the composer: a menu of this style that is opened in the
                // moment it is created can come up as small as its padding.
                QQC2.Menu {
                    id: attachMenu

                    // In the window's scene (also on Wayland, and in headless screenshots).
                    popupType: QQC2.Popup.Item
                    title: L10n.i18nc("@title:menu", "Attach")

                    QQC2.MenuItem {
                        objectName: "attachFiles"
                        icon.name: "document-open"
                        text: L10n.i18nc("@action:inmenu", "Files…")
                        onTriggered: root.pick(false)
                    }
                    QQC2.MenuItem {
                        objectName: "attachFolder"
                        icon.name: "folder-open"
                        text: L10n.i18nc("@action:inmenu", "Folder…")
                        onTriggered: root.pick(true)
                    }
                }
            }

            // The frame of the text area is drawn by the style into a texture of the area's size
            // in device pixels. On a display of scale 1.25 an item at a whole logical position
            // lies between two device pixels (measured: x 561.25, y 948.75 or 952.5 of a 1500x1000
            // picture), the texture is drawn resampled there, and its top and bottom lines come
            // out unequal (his report 2026-11-11: the top line wider than the bottom one). The box
            // takes the layout's room and puts the area on the device pixel grid: its size is
            // whole device pixels and its position is moved by the fraction its place in the
            // window leaves (`snapX`, `snapY`, 0 at scale 1).
            Item {
                id: fieldBox
                objectName: "fieldBox"
                readonly property real dpr: Math.max(1, Screen.devicePixelRatio)
                // How far the area moves to land on a device pixel (logical pixels).
                property real snapX: 0
                property real snapY: 0
                Layout.fillWidth: true
                Layout.maximumHeight: Math.floor(Kirigami.Units.gridUnit * 8 * fieldBox.dpr) / fieldBox.dpr
                Layout.alignment: Qt.AlignVCenter
                implicitHeight: Math.ceil(scroll.implicitHeight * fieldBox.dpr) / fieldBox.dpr

                function resnap(): void {
                    const at = fieldBox.mapToItem(null, 0, 0);
                    const dpr = fieldBox.dpr;
                    fieldBox.snapX = Math.round(at.x * dpr) / dpr - at.x;
                    fieldBox.snapY = Math.round(at.y * dpr) / dpr - at.y;
                }
                // (Nothing tells an item that its place in the window changed, so the signals of
                // the box, of the composer and of the window stand in for it.)
                onXChanged: fieldBox.resnap()
                onYChanged: fieldBox.resnap()
                onWidthChanged: fieldBox.resnap()
                onHeightChanged: fieldBox.resnap()
                Component.onCompleted: fieldBox.resnap()
                Connections {
                    target: root
                    function onXChanged(): void { fieldBox.resnap(); }
                    function onYChanged(): void { fieldBox.resnap(); }
                    function onWidthChanged(): void { fieldBox.resnap(); }
                    function onHeightChanged(): void { fieldBox.resnap(); }
                }
                Connections {
                    target: fieldBox.Window.window
                    function onWidthChanged(): void { fieldBox.resnap(); }
                    function onHeightChanged(): void { fieldBox.resnap(); }
                }

                QQC2.ScrollView {
                    id: scroll
                    x: fieldBox.snapX
                    y: fieldBox.snapY
                    width: Math.floor(fieldBox.width * fieldBox.dpr) / fieldBox.dpr
                    height: Math.floor(fieldBox.height * fieldBox.dpr) / fieldBox.dpr

                    QQC2.TextArea {
                        id: area

                        placeholderText: root.editing ? (root.composerModel.editCaption ? L10n.i18nc("@info:placeholder", "Caption") : L10n.i18nc("@info:placeholder", "Message")) : (root.hasFiles ? L10n.i18nc("@info:placeholder", "Add a caption") : L10n.i18nc("@info:placeholder", "Message"))
                        Accessible.name: placeholderText
                        wrapMode: TextEdit.Wrap
                        textFormat: TextEdit.PlainText
                        persistentSelection: true

                        onTextChanged: {
                            // With files waiting the text is their caption: how they are sent
                            // can depend on there being one, and on its length when it is long.
                            root.composerModel.setHasText(area.text.trim().length > 0);
                            if (root.hasFiles && !root.editing && (area.length > root.captionWorthTelling || root.captionTold)) {
                                captionSettle.restart();
                            }
                            if (root.restoring || root.editing || root.conversation === 0) {
                                return;
                            }
                            root.composerModel.setTyping(root.conversation, area.text.length > 0);
                            if (area.text.length > 0) {
                                typingStop.restart();
                            } else {
                                typingStop.stop();
                            }
                        }

                        // Pasting files (copied in a file manager) or an image attaches them; text
                        // pastes as usual.
                        Keys.onPressed: event => {
                            if (event.matches(StandardKey.Paste) && root.canAttach && !root.editing && root.composerModel.paste()) {
                                event.accepted = true;
                            }
                        }
                        // Up in an empty composer edits the last own message (as in most chat
                        // apps); elsewhere it moves the cursor.
                        Keys.onUpPressed: event => {
                            event.accepted = area.text.length === 0 && !root.editing && !root.hasFiles && root.composerModel.editLast(root.conversation);
                        }
                        Keys.onEscapePressed: event => {
                            event.accepted = root.cancel();
                        }

                        Keys.onReturnPressed: event => {
                            if (event.modifiers & Qt.ShiftModifier) {
                                event.accepted = false;
                            } else {
                                root.send();
                                event.accepted = true;
                            }
                        }
                        Keys.onEnterPressed: event => {
                            if (event.modifiers & Qt.ShiftModifier) {
                                event.accepted = false;
                            } else {
                                root.send();
                                event.accepted = true;
                            }
                        }
                    }
                }
            }

            QQC2.ToolButton {
                id: emojiButton
                icon.name: "smiley"
                text: L10n.i18nc("@action:button", "Emoji")
                display: QQC2.AbstractButton.IconOnly
                checkable: true
                checked: root.emojiPopup !== null && root.emojiPopup.visible
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.text: text
                Layout.alignment: Qt.AlignBottom
                onClicked: root.toggleEmoji()

                Component {
                    id: emojiComponent
                    EmojiPopup {
                        y: -height - Kirigami.Units.smallSpacing
                        x: emojiButton.width - width
                        onPicked: emoji => root.insert(emoji)
                    }
                }
            }

            QQC2.RoundButton {
                icon.name: root.editing ? "dialog-ok-apply" : "document-send"
                text: root.editing ? L10n.i18nc("@action:button", "Save") : L10n.i18nc("@action:button", "Send")
                display: QQC2.AbstractButton.IconOnly
                enabled: root.canSend
                highlighted: enabled
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.text: root.editing ? L10n.i18nc("@info:tooltip", "Save (Enter)") : L10n.i18nc("@info:tooltip", "Send (Enter)")
                Layout.alignment: Qt.AlignBottom
                onClicked: root.send()
            }
        }
    }

    // The file dialog (and the QtQuick.Dialogs import) is loaded on first use.
    Loader {
        id: fileDialogLoader
        onLoaded: {
            const dialog = fileDialogLoader.item as AttachDialog;
            if (dialog) {
                dialog.picked.connect(urls => root.attach(urls));
                dialog.closed.connect(() => Qt.callLater(() => fileDialogLoader.source = ""));
            }
        }
    }
}
