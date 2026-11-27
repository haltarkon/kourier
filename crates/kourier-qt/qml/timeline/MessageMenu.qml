pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

// The context menu of a message: a quick row of reactions, then what the message offers
// (viewing its picture, opening its file, playing its voice note, going to the message it
// quotes; reply, edit, copy, who reacted, its earlier versions, retry, deleting one of its
// attachments, delete). Entries the core does not offer for this message are not shown; a
// notice (a system row) offers only its removal from this account. Everything a pointer can
// do inside a row is here too, so the keyboard reaches it (the timeline is one tab stop).
QQC2.Menu {
    id: root
    required property TimelineModel chatModel
    required property ComposerController composerModel

    // The message (`TimelineActions` row description).
    property var row: null
    // Where the menu was opened (the popups it leads to open there too).
    property Item anchor: null

    readonly property var offers: root.row ? root.row.actions : ({})
    // Our reactions on the message.
    readonly property var mine: {
        const out = [];
        if (root.row) {
            for (const chip of root.row.reactions) {
                if (chip.mine) {
                    out.push(chip.emoji);
                }
            }
        }
        return out;
    }
    readonly property bool hasReactions: root.row !== null && root.row.reactions.length > 0
    readonly property bool canDelete: root.offers.deleteForMe === true || root.offers.deleteForEveryone === true
    // What activating the row's picture, file or voice note does now, and whether it quotes a
    // message that is here.
    readonly property string mediaAction: root.row && root.row.mediaAction ? root.row.mediaAction : ""
    readonly property bool quoted: root.row !== null && root.row.quoted === true
    readonly property bool canDeleteAttachment: root.offers.deleteAttachment === true && root.row !== null && root.row.attachments !== undefined && root.row.attachments.length > 0

    // The groups of entries, each non-empty exactly when one of its entries is shown. The separator
    // after a group is shown when that group is not empty and a later one is: so a separator
    // stands only BETWEEN two groups that are not empty, the menu never starts or ends with one
    // and never has two in a row (the menu of someone else's deleted message in a group is "Show
    // Sender's Page", a separator, "Delete…").
    readonly property bool hasQuick: root.offers.react === true
    // The attachments "Save As…" accepts (the core listed them; the row names them), and what the entry says.
    readonly property var saveIds: root.row !== null && root.row.saveIds !== undefined ? root.row.saveIds : []
    readonly property bool canSave: root.offers.saveAttachments === true && root.saveIds.length > 0
    // "Open in Slicer": the row's one attachment is a 3D model and the core offers it for saving
    // (the same condition as the save entry: the core decides, QML invents no rule).
    readonly property real modelAttachment: root.row !== null && root.row.modelAttachment !== undefined ? root.row.modelAttachment : 0
    readonly property bool canSlicer: root.canSave && root.modelAttachment > 0 && root.saveIds.length === 1 && root.saveIds[0] === root.modelAttachment
    readonly property var slicerRows: JSON.parse(App.slicers)
    // The "Open in Slicer" sub-menu (the window tests read its entries).
    readonly property alias slicerMenu: slicerSub
    readonly property bool hasMedia: root.mediaAction !== "" || root.quoted || root.canSave
    // "Select" (a window state: no rule of the core's decides it, so it is counted apart from the
    // row's `actions.any`): every row with a message id has it.
    readonly property bool hasSelect: root.row !== null && root.row.selectable === true
    readonly property bool hasMain: root.hasSelect || root.offers.react === true || root.offers.reply === true || root.offers.edit === true || root.offers.copy === true || root.offers.forward === true || root.hasReactions || (root.row !== null && root.row.edited === true)
    readonly property bool hasPages: root.pages.length > 0
    readonly property bool hasDeletes: root.offers.retry === true || root.offers.cancelSending === true || root.canDeleteAttachment || (root.canDelete && root.offers.takeBack !== true)

    // The pages the row offers (the core states which: the sender's, the mentioned people's).
    readonly property var pages: root.row !== null && root.row.pages !== undefined ? root.row.pages : []
    // The addresses "Copy Link Address" offers (none where the message offers no copy).
    readonly property var links: root.offers.copy === true && root.row !== null && root.row.links !== undefined ? root.row.links : []
    // How much of an entry's text fits: a longer name is elided here (it is whole in the entry's
    // accessible name), the menu does not grow with it.
    readonly property real pageTextWidth: Kirigami.Units.gridUnit * 20

    // In the window's scene (also on Wayland, and in headless screenshots).
    popupType: QQC2.Popup.Item

    // The slicers are looked up again (on a worker thread) each time the menu of a model opens.
    onAboutToShow: {
        if (root.canSlicer) {
            App.refreshSlicers();
        }
    }

    // The entry Qt made for the "Open in Slicer" sub-menu: shown (and enabled, and given room) only
    // while the core offers the model for saving; never removed.
    Component.onCompleted: {
        for (let i = 0; i < root.count; ++i) {
            const item = root.itemAt(i) as QQC2.MenuItem;
            if (item !== null && item.subMenu === slicerSub) {
                item.visible = Qt.binding(() => root.canSlicer);
                item.enabled = Qt.binding(() => root.canSlicer);
                item.height = Qt.binding(() => root.canSlicer ? item.implicitHeight : 0);
                item.icon.name = "document-open";
                break;
            }
        }
    }

    // Where the entries of the pages go: right after the separator that comes before them.
    function pagesAt(): int {
        for (let i = 0; i < root.count; ++i) {
            if (root.itemAt(i) === pagesSeparator) {
                return i + 1;
            }
        }
        return root.count;
    }

    // Where the entries of the links go: right after "Copy Text".
    function linksAt(): int {
        for (let i = 0; i < root.count; ++i) {
            if (root.itemAt(i) === copyEntry) {
                return i + 1;
            }
        }
        return root.count;
    }

    // An entry that takes no room while it does not apply. It is also disabled then: the
    // menu's keyboard navigation does not skip an item that is only invisible, so a hidden
    // entry could be reached and triggered with Down and Return.
    component Entry: QQC2.MenuItem {
        enabled: visible
        height: visible ? implicitHeight : 0
    }

    // The quick reactions; the last button opens the whole picker.
    Row {
        id: quickRow

        visible: root.offers.react === true
        height: visible ? implicitHeight : 0
        leftPadding: Kirigami.Units.smallSpacing
        rightPadding: Kirigami.Units.smallSpacing
        spacing: 0

        Repeater {
            model: App.emojiLists.pins
            delegate: QQC2.ToolButton {
                id: quickButton

                required property string modelData

                readonly property bool chosen: root.mine.indexOf(quickButton.modelData) >= 0

                implicitWidth: Math.round(Kirigami.Units.gridUnit * 2)
                implicitHeight: implicitWidth
                text: quickButton.modelData
                font.family: "emoji"
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.35
                checked: quickButton.chosen
                focusPolicy: Qt.NoFocus
                Accessible.name: quickButton.chosen ? L10n.i18nc("@action:button accessible", "Remove reaction %1", quickButton.modelData) : L10n.i18nc("@action:button accessible", "React with %1", quickButton.modelData)
                onClicked: {
                    App.react(root.row.messageId, quickButton.modelData, quickButton.chosen);
                    if (!quickButton.chosen) {
                        App.emojiLists.used(quickButton.modelData);
                    }
                    root.close();
                }
            }
        }
    }

    QQC2.MenuSeparator {
        visible: root.hasQuick && (root.hasMedia || root.hasMain || root.hasPages || root.hasDeletes)
        height: visible ? implicitHeight : 0
    }

    // The row's own action first: it is what Enter does on the row.
    Entry {
        objectName: "menuMedia"
        visible: root.mediaAction !== ""
        icon.name: {
            switch (root.mediaAction) {
            case "download":
                return "download";
            case "play":
                return "media-playback-start";
            case "pause":
                return "media-playback-pause";
            case "open":
                return "document-open";
            default:
                return "view-preview";
            }
        }
        text: root.row !== null && root.row.mediaLabel ? root.row.mediaLabel : ""
        onTriggered: TimelineActions.activate(root.row.messageId)
    }
    Entry {
        objectName: "menuSave"
        visible: root.canSave
        icon.name: Icons.save
        text: root.saveIds.length > 1 ? L10n.i18nc("@action:inmenu", "Save All…") : L10n.i18nc("@action:inmenu", "Save As…")
        onTriggered: MediaActions.save(root.saveIds)
    }
    // "Open in Slicer": a sub-menu declared with the menu, never inserted or removed (the Mute
    // pattern of the chat list's row menu): its generated entry is found at the start and bound.
    QQC2.Menu {
        id: slicerSub

        objectName: "menuSlicer"
        title: L10n.i18nc("@title:menu", "Open in Slicer")
        popupType: QQC2.Popup.Item

        // The table is fixed: four entries made once (see the viewer's header).
        Repeater {
            model: 4
            QQC2.MenuItem {
                required property int index
                readonly property var row: root.slicerRows[index]
                objectName: "menuSlicer-" + row.id
                icon.name: "document-open"
                text: row.installed ? row.name : L10n.i18nc("@action:inmenu, %1 the name of a slicer program", "%1 (not installed)", row.name)
                enabled: row.installed
                onTriggered: MediaActions.openInSlicer(root.modelAttachment, root.row.modelName ?? "", row.id)
            }
        }
        QQC2.MenuSeparator {}
        QQC2.MenuItem {
            objectName: "menuSlicer-other"
            icon.name: "document-open"
            text: L10n.i18nc("@action:inmenu", "Other Application…")
            onTriggered: MediaActions.openInSlicer(root.modelAttachment, root.row.modelName ?? "", "other")
        }
    }
    Entry {
        objectName: "menuQuote"
        visible: root.quoted
        icon.name: "go-jump"
        text: L10n.i18nc("@action:inmenu", "Go to Quoted Message")
        onTriggered: TimelineActions.quote(root.row.messageId)
    }
    QQC2.MenuSeparator {
        visible: root.hasMedia && (root.hasMain || root.hasPages || root.hasDeletes)
        height: visible ? implicitHeight : 0
    }

    Entry {
        visible: root.offers.react === true
        icon.name: "smiley-add"
        text: L10n.i18nc("@action:inmenu", "Add Reaction…")
        onTriggered: TimelineActions.picker(root.anchor, root.row)
    }
    Entry {
        visible: root.offers.reply === true
        icon.name: Icons.reply
        text: L10n.i18nc("@action:inmenu", "Reply")
        onTriggered: root.composerModel.replyTo(root.chatModel.conversationId, root.row.messageId)
    }
    Entry {
        visible: root.offers.edit === true
        icon.name: "document-edit"
        text: L10n.i18nc("@action:inmenu", "Edit")
        onTriggered: root.composerModel.startEdit(root.chatModel.conversationId, root.row.messageId)
    }
    Entry {
        objectName: "menuForward"
        visible: root.offers.forward === true
        icon.name: Icons.forward
        text: L10n.i18nc("@action:inmenu", "Forward…")
        onTriggered: App.forwardOpen([root.row.messageId])
    }
    Entry {
        id: copyEntry

        visible: root.offers.copy === true
        icon.name: "edit-copy"
        text: L10n.i18nc("@action:inmenu", "Copy Text")
        onTriggered: App.copyText(root.row.copyText)
    }
    // "Save as Markdown…": right under "Copy Text" (both act on the text). The core's flag for this
    // message decides whether it is here; the chat's verdict is Export Selected's: in a chat that
    // refuses an export the entry is shown OFF with the same reason (a guard over it tells it, as the
    // selection bar's button does) and Down + Return cannot reach it.
    Entry {
        id: markdownEntry

        objectName: "menuSaveMarkdown"
        readonly property bool refused: root.chatModel.exportOff !== ""
        visible: root.offers.saveMarkdown === true
        enabled: markdownEntry.visible && !markdownEntry.refused
        icon.name: Icons.save
        text: L10n.i18nc("@action:inmenu", "Save as Markdown…")
        Accessible.description: markdownEntry.refused ? Style.plain(root.chatModel.exportOff) : ""
        onTriggered: MediaActions.saveMarkdown(root.row.messageId)

        MouseArea {
            objectName: "menuSaveMarkdownGuard"
            anchors.fill: parent
            enabled: markdownEntry.visible && markdownEntry.refused
            hoverEnabled: true
            acceptedButtons: Qt.NoButton
            QQC2.ToolTip.visible: enabled && containsMouse
            QQC2.ToolTip.text: Style.plain(root.chatModel.exportOff)
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
    }
    // One entry for each link of the text. No network has a link to one message: these are the
    // links the message holds.
    Instantiator {
        model: root.links
        delegate: Entry {
            id: linkEntry

            required property string modelData

            objectName: "menuCopyLink"
            icon.name: "edit-copy"
            // (With several links the entry says which; "&" as for the pages' entries.)
            text: root.links.length === 1 ? L10n.i18nc("@action:inmenu", "Copy Link Address") : linkText.elidedText.replace(/&/g, "&&")
            Accessible.name: L10n.i18nc("@action:inmenu accessible, %1 the address", "Copy Link Address %1", linkEntry.modelData)
            onTriggered: App.copyShown(linkEntry.modelData)

            TextMetrics {
                id: linkText
                font: linkEntry.font
                elide: Text.ElideMiddle
                elideWidth: root.pageTextWidth
                text: L10n.i18nc("@action:inmenu, %1 the address", "Copy %1", linkEntry.modelData)
            }
        }
        onObjectAdded: (index, object) => root.insertItem(root.linksAt() + index, object)
        onObjectRemoved: (index, object) => root.removeItem(object)
    }
    Entry {
        visible: root.hasReactions
        icon.name: "view-list-details"
        text: L10n.i18nc("@action:inmenu", "Show Reactions")
        onTriggered: TimelineActions.reactions(root.anchor, root.row)
    }
    Entry {
        visible: root.row !== null && root.row.edited === true
        icon.name: "view-history"
        text: L10n.i18nc("@action:inmenu", "Edit History")
        onTriggered: TimelineActions.history(root.row)
    }

    Entry {
        objectName: "menuSelect"
        visible: root.hasSelect
        icon.name: root.row !== null && root.row.selected === true ? Icons.deselect : Icons.select
        text: root.row !== null && root.row.selected === true ? L10n.i18nc("@action:inmenu", "Deselect") : L10n.i18nc("@action:inmenu", "Select")
        onTriggered: TimelineActions.select(root.row.messageId)
    }

    QQC2.MenuSeparator {
        id: pagesSeparator
        visible: root.hasMain && (root.hasPages || root.hasDeletes)
        height: visible ? implicitHeight : 0
    }

    // "Show Sender's Page" and "Show <name>'s Page", one per person: made for the row the menu is
    // opened for and put after the separator. The entries come from the core (`row.pages`), the
    // text of each is plain text (a name from the network), elided to `pageTextWidth`.
    Instantiator {
        model: root.pages
        delegate: Entry {
            id: page

            required property var modelData

            objectName: "menuPage"
            icon.name: "user-identity"
            // (A name from the network may hold "&", which a menu entry reads as a mnemonic: the
            // "&" would vanish and the letter after it would trigger the entry. "&&" is the
            // literal one. The accessible name and the metrics keep the single "&".)
            text: pageText.elidedText.replace(/&/g, "&&")
            Accessible.name: Style.plain(page.modelData.label)
            // (The entry of a paused send, "Show %1's Safety Number" (BQ-3), opens the level of the number too.)
            onTriggered: page.modelData.safety ? TimelineActions.safety(page.modelData.user) : TimelineActions.person(page.modelData.user)

            TextMetrics {
                id: pageText
                font: page.font
                elide: Text.ElideRight
                elideWidth: root.pageTextWidth
                text: Style.plain(page.modelData.label)
            }
        }
        onObjectAdded: (index, object) => root.insertItem(root.pagesAt() + index, object)
        onObjectRemoved: (index, object) => root.removeItem(object)
    }

    QQC2.MenuSeparator {
        visible: root.hasPages && root.hasDeletes
        height: visible ? implicitHeight : 0
    }

    Entry {
        visible: root.offers.retry === true
        icon.name: "view-refresh"
        text: L10n.i18nc("@action:inmenu", "Send Again")
        onTriggered: App.retryMessage(root.row.messageId)
    }
    // Nobody has the message yet: it is simply taken back; or it is on its way and the core can
    // still stop it (its upload is moving and nobody can have it: `cancelSending`).
    Entry {
        objectName: "menuCancel"
        visible: root.offers.cancelSending === true
        icon.name: "trash-empty"
        text: root.row !== null && root.row.failed ? L10n.i18nc("@action:inmenu", "Delete") : L10n.i18nc("@action:inmenu", "Cancel Sending")
        onTriggered: App.cancelMessage(root.row.messageId)
    }
    // One attachment goes, the message stays. (The quiet icon of the deletes that are for
    // this account only, as on the question's own button; the red one marks what reaches
    // other people.)
    Entry {
        objectName: "menuDeleteAttachment"
        visible: root.canDeleteAttachment
        icon.name: "trash-empty"
        text: L10n.i18nc("@action:inmenu", "Delete Attachment…")
        onTriggered: TimelineActions.removeAttachment(root.row)
    }
    Entry {
        visible: root.canDelete && root.offers.takeBack !== true
        icon.name: "trash-empty"
        text: L10n.i18nc("@action:inmenu", "Delete…")
        onTriggered: TimelineActions.remove(root.row)
    }
}
