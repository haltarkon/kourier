pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import app.kourier

// The grid of chat groups (the layout, `App.layout`): one `GroupView` per row of `App.layout.groups` at the
// rectangle Rust computed, and one thin divider per row of `App.layout.dividers`. Rust owns the geometry;
// this page tells it the room and the smallest group (`setArea`). In the narrow form only the focused group
// shows, full size; its tab row holds every tab of every group, with the drawer button and Back before it.
Kirigami.Page {
    id: bench

    // The window is too narrow for the list beside the grid (the form "narrow"): the focused group alone.
    property bool narrow: false
    // How far the window moved the page to the right by letting the list column grow over it (the Search overlay of a
    // rail window): the content is drawn back where it was by negative padding. (Not a `transform`: the page row
    // sets that list itself.)
    property real shiftBy: 0
    // A chat column needs at least 20 grid units; a group is this high at least (tab row, status line, three
    // rows of messages, the composer).
    readonly property real groupMinWidth: Kirigami.Units.gridUnit * 20
    readonly property real groupMinHeight: Kirigami.Units.gridUnit * 14
    // The grid is mirrored in a right-to-left window (the window's own direction, as the rest of the window: the side
    // area, the strip, every page): the layout's FIRST group stands at the right and its dividers follow. The model
    // keeps its order (the saved form is the same in any language); `mapX` is the ONE place that turns the model's x
    // into the screen's and back (the same turn both ways), and `GroupDrop.modelEdge` turns a pointer's side into the
    // model's edge.
    readonly property bool gridMirrored: bench.LayoutMirroring.enabled
    readonly property alias groups: groupRepeater
    readonly property alias dividers: dividerRepeater

    // What the groups say to the window.
    signal archiveAsked(real conv)
    signal unarchiveAsked(real conv)
    signal untilAsked(real conv, var back)
    signal searchAsked
    signal chooseBesideAsked
    signal swapChatsAsked
    signal closeChatAsked
    signal closeTabAsked(int tab)
    signal composerAsked
    signal forwardRefused(int count, string chat)
    signal backToList
    // The Settings page has to be placed (a group began or stopped showing it).
    signal settingsPlaceAsked
    // The window's one Settings page and its one details page.
    property SettingsPage settingsPage: null
    property DetailsTab details: null
    // The window's one viewer tab (L8a): Back in the viewer shows the tab it came from.
    property ViewerTab viewerTab: null
    // A group view was made or went (`groups.itemAt` has no signal of its own).
    signal groupViewsChanged

    // The group with this id, or null.
    function groupView(groupId: int): GroupView {
        for (let i = 0; i < groupRepeater.count; ++i) {
            const view = groupRepeater.itemAt(i) as GroupView;
            if (view !== null && view.groupId === groupId) {
                return view;
            }
        }
        return null;
    }

    // The focused group's view, or null.
    function focusedGroup(): GroupView {
        return bench.groupView(App.layout.focusedGroup);
    }

    // The x of a rectangle `x` wide `w` (a divider: `w` 0) in the other direction: the model's to the screen's, or the
    // screen's to the model's.
    function mapX(x: real, w: real): real {
        return bench.gridMirrored ? bench.width - x - w : x;
    }

    // Tells Rust the room.
    function reportArea(): void {
        if (bench.width > 0 && bench.height > 0) {
            App.layout.setArea(bench.width, bench.height, bench.groupMinWidth, bench.groupMinHeight);
        }
    }

    padding: 0
    leftPadding: -bench.shiftBy
    rightPadding: bench.shiftBy
    globalToolBarStyle: Kirigami.ApplicationHeaderStyle.None
    Kirigami.ColumnView.fillWidth: true
    Kirigami.Theme.colorSet: Kirigami.Theme.View
    Kirigami.Theme.inherit: false
    onWidthChanged: bench.reportArea()
    onHeightChanged: bench.reportArea()
    Component.onCompleted: bench.reportArea()
    // Back (Alt+Left) closes what the focused group shows over its chat: Settings' About, a viewer, the details page.
    // False: there was nothing to close, and Back is the page row's (the chat list).
    function takeBack(): bool {
        const view = bench.focusedGroup();
        if (view === null) {
            return false;
        }
        if (view.settingsShown && bench.settingsPage?.about) {
            bench.settingsPage.closeAbout();
            return true;
        }
        if (view.viewerShown && bench.viewerTab !== null) {
            bench.viewerTab.back();
            return true;
        }
        return view.page.goBack();
    }
    // For a caller of the page row's `goBack`. The window's own Back shortcut asks `takeBack` first: on Qt 6.12 a
    // signal handler gets a copy of the row's event object, so the row never hears this answer.
    onBackRequested: event => event.accepted = bench.takeBack()

    background: Rectangle {
        color: Kirigami.Theme.backgroundColor
    }

    Repeater {
        id: groupRepeater

        model: App.layout.groups
        onItemAdded: bench.groupViewsChanged()
        onItemRemoved: bench.groupViewsChanged()

        GroupView {
            id: view

            required property var model

            groupId: view.model.groupId
            slot: view.model.slot
            focused: view.model.focused
            kind: view.model.kind
            settingsPage: bench.settingsPage
            details: bench.details
            narrow: bench.narrow
            mirrored: bench.gridMirrored
            x: bench.narrow ? 0 : bench.mapX(view.model.x, view.model.width)
            y: bench.narrow ? 0 : view.model.y
            width: bench.narrow ? bench.width : view.model.width
            height: bench.narrow ? bench.height : view.model.height
            visible: !bench.narrow || view.model.focused
            listed: !bench.narrow || view.model.focused
            onArchiveAsked: conv => bench.archiveAsked(conv)
            onUnarchiveAsked: conv => bench.unarchiveAsked(conv)
            onUntilAsked: (conv, back) => bench.untilAsked(conv, back)
            onSearchAsked: bench.searchAsked()
            onChooseBesideAsked: bench.chooseBesideAsked()
            onSwapChatsAsked: bench.swapChatsAsked()
            onCloseChatAsked: bench.closeChatAsked()
            onCloseTabAsked: tab => bench.closeTabAsked(tab)
            onComposerAsked: bench.composerAsked()
            onForwardRefused: (count, chat) => bench.forwardRefused(count, chat)
            onBackToList: bench.backToList()
            onViewerBackAsked: bench.viewerTab?.back()
            onSettingsPlaceAsked: bench.settingsPlaceAsked()
        }
    }

    Repeater {
        id: dividerRepeater

        model: App.layout.dividers

        Item {
            id: divider

            required property var model
            readonly property bool vertical: divider.model.axis === "row"
            readonly property real grab: Kirigami.Units.smallSpacing * 2

            objectName: "divider-" + divider.model.dividerId
            visible: !bench.narrow
            x: divider.vertical ? bench.mapX(divider.model.x, 0) - divider.grab : bench.mapX(divider.model.x, divider.model.length)
            y: divider.vertical ? divider.model.y : divider.model.y - divider.grab
            width: divider.vertical ? divider.grab * 2 : divider.model.length
            height: divider.vertical ? divider.model.length : divider.grab * 2
            z: 5
            Accessible.role: Accessible.Splitter
            Accessible.name: divider.vertical ? L10n.i18nc("@info:tooltip accessible name of a divider between two chats side by side", "Resize the chats beside each other") : L10n.i18nc("@info:tooltip accessible name of a divider between two chats above each other", "Resize the chats above each other")

            Kirigami.Separator {
                anchors.horizontalCenter: divider.vertical ? parent.horizontalCenter : undefined
                anchors.verticalCenter: divider.vertical ? undefined : parent.verticalCenter
                anchors.top: divider.vertical ? parent.top : undefined
                anchors.bottom: divider.vertical ? parent.bottom : undefined
                anchors.left: divider.vertical ? undefined : parent.left
                anchors.right: divider.vertical ? undefined : parent.right
            }

            MouseArea {
                id: handle

                // The position of the pointer in the layout's own coordinates (the model's x, so a mirrored window's
                // pointer is turned back).
                function at(mouse: var): real {
                    const p = handle.mapToItem(bench, mouse.x, mouse.y);
                    return divider.vertical ? bench.mapX(p.x, 0) : p.y;
                }

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: divider.vertical ? Qt.SplitHCursor : Qt.SplitVCursor
                onPositionChanged: mouse => {
                    if (handle.pressed) {
                        App.layout.dragDivider(divider.model.dividerId, handle.at(mouse));
                    }
                }
                // The layout is written once, at the release.
                onReleased: App.layout.endDrag()
                onDoubleClicked: App.layout.resize(divider.model.dividerId, 0.5)
            }
        }
    }
}
