pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// One group of the workbench: ONE row with the group's tabs (a Breeze tab bar) and, at its right end, the
// toolbar of the shown page's actions; under it a thin status line (members, typing, last seen: the button that
// opens the person's or the group's page); then the group's ONE chat page, made once and bound to its slot's
// models, so a switch between tabs switches rows and not pages. Nothing here is a `PageRow`: Kirigami draws a
// page's own header only inside one, so the group draws it.
Item {
    id: group

    // From the group's row of `App.layout.groups` (the workbench sets them).
    property int groupId: 0
    property int slot: 0
    property bool focused: false
    // The window shows one group alone (the narrow form): its tab row holds every tab of every group, and starts
    // with the drawer's menu button and a Back button to the list.
    property bool narrow: false
    // The workbench is mirrored (a right-to-left window): a drop on a side of this group names the model's other edge.
    property bool mirrored: false
    // The group stands in the window's row now (the narrow form lists only the focused one).
    property bool listed: true
    // The kind of the group's active tab ("settings": the window's one Settings page stands in the page area).
    property string kind: ""
    readonly property bool settingsShown: group.kind === "settings"
    // The window's one Settings page (null until it is first needed).
    property SettingsPage settingsPage: null
    readonly property alias settingsHost: settingsHost
    // The details tab (L7b: a person's or a group's page) is the active tab: the window's one `DetailsPanel` stands in
    // `detailsHost`, in place of the chat.
    readonly property bool detailsShown: group.kind === "person" || group.kind === "group"
    property DetailsTab details: null
    readonly property alias detailsHost: detailsHost
    // The viewer tab (L8a: a picture, an album or a 3D model) is the active tab: the window's one viewer item stands in
    // `viewerHost`, in place of the chat (and its toolbar and status line).
    readonly property bool viewerShown: group.kind === "viewer"
    readonly property alias viewerHost: viewerHost
    // The Search tab (L8b) is the active tab: the window's one `SearchPanel` stands in `searchHost`, in place of the chat.
    readonly property bool searchShown: group.kind === "search"
    readonly property alias searchHost: searchHost
    onSearchShownChanged: group.settingsPlaceAsked()
    onDetailsShownChanged: group.settingsPlaceAsked()
    onViewerShownChanged: group.settingsPlaceAsked()
    onSettingsShownChanged: group.settingsPlaceAsked()
    onSettingsPageChanged: group.settingsPlaceAsked()
    Component.onCompleted: {
        if (group.settingsShown || group.detailsShown || group.viewerShown || group.searchShown) {
            group.settingsPlaceAsked();
        }
    }

    // What the page says to the window.
    signal archiveAsked(real conv)
    signal unarchiveAsked(real conv)
    signal untilAsked(real conv, var back)
    signal searchAsked
    signal chooseBesideAsked
    signal swapChatsAsked
    signal closeChatAsked
    // A tab's close button or a middle click on it: the window closes it and gives the keyboard to the tab that
    // becomes active (the list after the last one).
    signal closeTabAsked(int tab)
    // A click on a tab: the keyboard goes to the composer of the group that shows (the window knows which).
    signal composerAsked
    signal forwardRefused(int count, string chat)
    // The narrow form's Back at the viewer tab.
    signal viewerBackAsked
    // The narrow form's Back.
    signal backToList
    // The Settings page, the details page or the viewer has to be put into (or taken out of) this group's page area.
    signal settingsPlaceAsked

    readonly property alias page: chat
    readonly property alias tabBar: tabs
    readonly property alias tabButtons: tabsRepeater
    readonly property alias toolbar: actionBar
    readonly property alias statusLine: status
    // The room of the overflow button, and of the buttons before the tabs.
    readonly property real overflowWidth: Kirigami.Units.gridUnit * 2.5
    readonly property real leadWidth: (drawerHandle.visible ? drawerHandle.width : 0) + (back.visible ? back.width : 0)
    readonly property alias drawerButton: drawerHandle
    readonly property alias backButton: back
    // The window's own drawer (its handle's icon and words are Kirigami's).
    readonly property Kirigami.GlobalDrawer drawer: ((QQC2.ApplicationWindow.window as Kirigami.ApplicationWindow)?.globalDrawer as Kirigami.GlobalDrawer) ?? null
    // The tabs of the row: the group's own (a model of `App.layout`, made at the first ask), or in the narrow form
    // the shown group's row holds EVERY tab of every group in reading order. (A group that is not shown keeps its own
    // tabs: the desktop style's tab bar reads the height of its first tab when it is made, and an empty one fails.)
    readonly property var tabsModel: group.narrow && group.listed ? App.layout.allTabs : App.layout.tabsOf(group.groupId)

    // The tab row is ONE Tab stop (KDE's QTabBar, the side panel's `tabEntry`): the key tab is the shown one, unless the
    // keyboard has moved to another tab of the row with the arrows (then that one, until the row loses the focus).
    property Item focusedTab: null
    readonly property Item shownTab: (tabsRepeater.count, tabsRepeater.itemAt(tabs.currentIndex))
    readonly property Item keyTab: group.focusedTab ?? group.shownTab
    // A width of the tab row changed since the row was last scrolled (`revealCurrentTab`).
    property bool revealWanted: false

    // The keyboard moves to the tab at `index` of the row, without showing it (a shown chat is marked read);
    // before the first and after the last it stays where it is.
    function focusTabAt(index: int): void {
        const t = tabsRepeater.itemAt(index);
        if (t !== null) {
            t.forceActiveFocus(Qt.TabFocusReason);
            (tabs.contentItem as ListView)?.positionViewAtIndex(index, ListView.Contain);
        }
    }

    // The narrow form's Back: out of About, one level of the details page (at its bottom level the origin chat's tab),
    // else to the list.
    function backAsked(): void {
        if (group.settingsShown && group.settingsPage?.about) {
            group.settingsPage.closeAbout();
        } else if (group.viewerShown) {
            group.viewerBackAsked();
        } else if (!chat.goBack()) {
            group.backToList();
        }
    }

    // Scrolls the tab row so that the shown tab is whole in it: a click or a key moves the row as little as that
    // takes (a tab in view never moves under the pointer), a reveal starts from the row's beginning.
    function showCurrentTab(): void {
        const list = tabs.contentItem as ListView;
        if (list !== null && tabs.currentIndex >= 0) {
            if (group.revealWanted) {
                list.positionViewAtBeginning();
            }
            list.positionViewAtIndex(tabs.currentIndex, ListView.Contain);
        }
        group.revealWanted = false;
    }

    // The row or its tabs changed width (a tab came or went, a title, the narrow row's model, the window): the
    // shown tab is revealed from the row's beginning, so where the row ends up depends on its final widths alone.
    // A Contain from where the row stood made it depend on the order of the changes (the narrow `persontab` picture
    // flapped between two scrolls: an idle start shrank the row tick by tick and the view stopped at its end).
    function revealCurrentTab(): void {
        group.revealWanted = true;
        Qt.callLater(group.showCurrentTab);
    }

    // A wheel turn over the tab row moves it sideways (a horizontal ListView takes only the horizontal wheel itself).
    function scrollTabs(turn: real): void {
        const list = tabs.contentItem as ListView;
        if (list !== null) {
            const most = list.originX + Math.max(0, list.contentWidth - list.width);
            list.contentX = Math.max(list.originX, Math.min(most, list.contentX - turn));
        }
    }

    objectName: "group-" + group.groupId
    // A group paints nothing outside its own rectangle: the timeline keeps rows above and below its view, and
    // in a split those would lie over the neighbouring group.
    clip: true
    Kirigami.Theme.colorSet: Kirigami.Theme.View
    Kirigami.Theme.inherit: false

    // "Focus decides": a press in the group, on its tabs or its page, focuses it. The handler is passive (it takes
    // no grab), so the press still reaches what is under it.
    PointHandler {
        acceptedButtons: Qt.AllButtons
        onActiveChanged: {
            if (active && !group.focused) {
                App.layout.focus(group.groupId);
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Kirigami.Theme.backgroundColor
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // The group's head (tabs and toolbar, status line, separator) on its own opaque plate ABOVE the page, so the
        // timeline's rows above its view lie under the head, as they lay under a page header. The page itself is
        // not clipped: with a clip on the page, the software renderer (the screenshots) kept the pixels of a row
        // that lay above the page before the details panel narrowed the timeline (a bubble over the toolbar in the
        // `person` picture).
        Rectangle {
            id: head

            z: 1
            color: Kirigami.Theme.backgroundColor
            implicitHeight: headColumn.implicitHeight
            Layout.fillWidth: true

            ColumnLayout {
                id: headColumn

                anchors.left: parent.left
                anchors.right: parent.right
                spacing: 0

                RowLayout {
                    id: tabRow

                    spacing: 0
                    Layout.fillWidth: true

                    // The narrow form's drawer button (the wide window's drawer is a side panel): Kirigami's own handle
                    // button is not in the Tab order and has no accessible name, so the group draws its own with the
                    // handle's icon, tooltip and name.
                    QQC2.ToolButton {
                        id: drawerHandle

                        objectName: "groupDrawerButton"
                        visible: group.narrow && group.drawer !== null
                        icon.name: group.drawer?.handleClosedIcon.name ?? "application-menu"
                        icon.source: group.drawer?.handleClosedIcon.source ?? ""
                        display: QQC2.AbstractButton.IconOnly
                        text: group.drawer?.handleClosedToolTip ?? ""
                        QQC2.ToolTip.visible: hovered
                        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                        QQC2.ToolTip.text: text
                        Accessible.name: text
                        onClicked: group.drawer.open()
                    }

                    QQC2.ToolButton {
                        id: back

                        objectName: "groupBack"
                        visible: group.narrow
                        icon.name: "go-previous"
                        text: L10n.i18nc("@action:button", "Back")
                        display: QQC2.AbstractButton.IconOnly
                        QQC2.ToolTip.visible: hovered
                        QQC2.ToolTip.text: text
                        Accessible.name: text
                        // Back is the open details panel's first (one level back), else the list's.
                        onClicked: {
                            group.backAsked();
                        }
                    }

                    QQC2.TabBar {
                        id: tabs

                        objectName: "tabBar-" + group.groupId
                        // The tabs take what the toolbar leaves and keep their own widths: a row that is too long
                        // scrolls sideways (the wheel too).
                        Layout.fillWidth: true
                        Layout.minimumWidth: Math.min(tabs.contentWidth, Math.max(0, group.width - group.leadWidth - group.overflowWidth))
                        Layout.preferredWidth: tabs.contentWidth
                        Layout.maximumWidth: tabs.contentWidth
                        Layout.alignment: Qt.AlignLeft
                        // The desktop style's own list reads the height of its first tab, which an empty group ("No chat
                        // open") does not have: the same list, guarded.
                        contentItem: ListView {
                            implicitWidth: contentWidth
                            implicitHeight: tabs.contentModel.count > 0 ? tabs.contentModel.get(0).height : 0
                            model: tabs.contentModel
                            currentIndex: tabs.currentIndex
                            spacing: 0
                            orientation: ListView.Horizontal
                            boundsBehavior: Flickable.StopAtBounds
                            flickableDirection: Flickable.AutoFlickIfNeeded
                            clip: true
                            highlightMoveDuration: 0
                        }
                        // The shown tab is always in view (the group's tab changes by a click, a key or a close).
                        onCurrentIndexChanged: Qt.callLater(group.showCurrentTab)
                        onWidthChanged: group.revealCurrentTab()
                        onContentWidthChanged: group.revealCurrentTab()

                        WheelHandler {
                            target: null
                            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                            onWheel: event => group.scrollTabs(event.angleDelta.x !== 0 ? event.angleDelta.x : event.angleDelta.y)
                        }

                        Repeater {
                            id: tabsRepeater

                            model: group.tabsModel
                            // The desktop style's TabBar has a child of its own (its StyleItem), and the first child
                            // makes the Container build the style's list before this file's `contentItem` replaces it;
                            // the Repeater lands in THAT list, which stays hidden, and every tab the Repeater makes later
                            // (a tab opened in this group, the narrow row's model) is a child of it: the bar never takes
                            // it in, it is not drawn, `currentIndex` turns -1. Moved into the list that is shown, where
                            // the Container watches its children (as under Qt's own styles). `tabs_win_ui` `*-kde`.
                            Component.onCompleted: {
                                const host = (tabs.contentItem as ListView)?.contentItem ?? null;
                                if (host !== null && tabsRepeater.parent !== host) {
                                    tabsRepeater.parent = host;
                                }
                            }

                            QQC2.TabButton {
                                id: tab

                                required property var model
                                // The shown tab: its group's active one; in the narrow row the focused group's alone.
                                readonly property bool shown: (group.narrow ? tab.model?.current : tab.model?.active) === true
                                readonly property string label: Style.plain(tab.model.title)
                                readonly property Item accent: accentLine
                                // The shown tab of a group that does not have the focus is plain (Kate's inactive
                                // view): the style's own "selected" look (its top line) is switched off for it.
                                readonly property bool plain: tab.shown && !group.focused && !group.narrow
                                // The shown tab that carries the style's own line (what `plain` switches off).
                                readonly property bool lined: tab.shown && !tab.plain

                                objectName: "tab-" + tab.model.tabId
                                focusPolicy: group.keyTab === tab ? Qt.TabFocus : Qt.NoFocus
                                onActiveFocusChanged: {
                                    if (tab.activeFocus) {
                                        group.focusedTab = tab;
                                    } else if (group.focusedTab === tab) {
                                        group.focusedTab = null;
                                    }
                                }
                                implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset, implicitContentWidth + leftPadding + rightPadding)
                                // An explicit width: the bar gives a button without one a share of ITS width, and the row's width
                                // reads the buttons' (a binding loop on the bar's implicitWidth).
                                width: tab.implicitWidth
                                Accessible.name: tab.label
                                onShownChanged: {
                                    if (tab.shown) {
                                        tabs.currentIndex = QQC2.TabBar.index;
                                    }
                                }
                                Component.onCompleted: {
                                    if (tab.shown) {
                                        tabs.currentIndex = QQC2.TabBar.index;
                                    }
                                }
                                Binding {
                                    // Only the desktop style's background has the property (another style's is a Rectangle).
                                    target: tab.background?.selected !== undefined ? tab.background : null
                                    property: "selected"
                                    value: false
                                    when: tab.plain
                                }
                                // A tab of another group (the narrow row) focuses that group too: one call.
                                onClicked: {
                                    App.layout.show(tab.model.tabId);
                                    Qt.callLater(group.composerAsked);
                                }

                                // The keys (a function of their own so a test can hand it a stand-in auto-repeat). Left and
                                // Right (swapped in a right-to-left window), Home and End move the keyboard along the row;
                                // Space (the style's click), Return and Enter show the tab as a click does. Every repeat of a
                                // held key is taken but Tab and Backtab.
                                Keys.onPressed: event => tab.pressKey(event)
                                function pressKey(event: var): void {
                                    if (event.isAutoRepeat && event.key !== Qt.Key_Tab && event.key !== Qt.Key_Backtab) {
                                        event.accepted = true;
                                        return;
                                    }
                                    if ((event.modifiers & ~Qt.KeypadModifier) !== Qt.NoModifier) {
                                        return;
                                    }
                                    const at = tab.keyTarget(event.key);
                                    if (at !== null) {
                                        group.focusTabAt(at);
                                        event.accepted = true;
                                    } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                                        tab.clicked();
                                        event.accepted = true;
                                    }
                                }
                                // The index of the tab an arrow, Home or End key goes to (-1 or past the last: none there), null for another key.
                                function keyTarget(key: int): var {
                                    const here = QQC2.TabBar.index;
                                    const flip = tab.LayoutMirroring.enabled ? -1 : 1;
                                    switch (key) {
                                    case Qt.Key_Left:
                                        return here - flip;
                                    case Qt.Key_Right:
                                        return here + flip;
                                    case Qt.Key_Home:
                                        return 0;
                                    case Qt.Key_End:
                                        return tabsRepeater.count - 1;
                                    }
                                    return null;
                                }

                                // A double click keeps a preview tab (the button's own signal: a TapHandler beside the
                                // button's press handling never counted a second tap); a middle click closes any tab.
                                onDoubleClicked: {
                                    if (tab.model.preview) {
                                        App.layout.pin(tab.model.tabId);
                                    }
                                }
                                TapHandler {
                                    acceptedButtons: Qt.MiddleButton
                                    onTapped: group.closeTabAsked(tab.model.tabId)
                                }
                                // A drag past the start distance moves the tab (reorder, between groups, onto an edge); the
                                // narrow form's one row of every group has no place to drop it.
                                PlaceDragger {
                                    kind: "tab"
                                    ident: tab.model.tabId
                                    title: tab.label
                                    fromGroup: group.groupId
                                    fromIndex: tab.QQC2.TabBar.index
                                    enabled: !group.narrow
                                }

                                contentItem: RowLayout {
                                    spacing: Kirigami.Units.smallSpacing

                                    Avatar {
                                        visible: tab.model.kind === "chat" || tab.model.kind === "person" || tab.model.kind === "group"
                                        name: tab.model.title
                                        source: tab.model.kind === "viewer" || tab.model.kind === "search" ? "" : tab.model.avatar
                                        implicitWidth: Kirigami.Units.iconSizes.smallMedium
                                        implicitHeight: Kirigami.Units.iconSizes.smallMedium
                                    }
                                    // Settings' tab (L7a): the settings icon where a chat's tab has its avatar.
                                    Kirigami.Icon {
                                        objectName: "tabIcon"
                                        visible: tab.model.kind === "settings" || tab.model.kind === "viewer" || tab.model.kind === "search"
                                        // (A viewer or Search tab's avatar role holds its icon name.)
                                        source: tab.model.kind === "viewer" || tab.model.kind === "search" ? tab.model.avatar : "configure"
                                        fallback: "image-x-generic"
                                        implicitWidth: Kirigami.Units.iconSizes.smallMedium
                                        implicitHeight: Kirigami.Units.iconSizes.smallMedium
                                    }
                                    QQC2.Label {
                                        objectName: "tabTitle"
                                        text: tab.label
                                        textFormat: Text.PlainText
                                        elide: Text.ElideRight
                                        // In a group without the focus only the shown tab keeps the normal colour.
                                        color: group.focused || group.narrow || tab.shown ? Kirigami.Theme.textColor : Style.secondary(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
                                        font: Style.styled(Kirigami.Theme.defaultFont, {
                                            "italic": tab.model.preview
                                        })
                                        Layout.maximumWidth: Kirigami.Units.gridUnit * 12
                                        Layout.fillWidth: true
                                    }
                                    UnreadPill {
                                        visible: tab.model.unread > 0
                                        count: tab.model.unread
                                        compact: true
                                    }
                                    QQC2.ToolButton {
                                        objectName: "tabClose"
                                        // The plain cross (Kirigami's close buttons, VS Code's tabs): the toolbar's
                                        // Close Chat keeps the boxed one, so the row does not show it twice.
                                        icon.name: "window-close"
                                        text: L10n.i18nc("@action:button, %1 a tab's title", "Close %1", tab.label)
                                        display: QQC2.AbstractButton.IconOnly
                                        focusPolicy: Qt.NoFocus
                                        flat: true
                                        implicitWidth: Kirigami.Units.iconSizes.smallMedium + Kirigami.Units.smallSpacing
                                        implicitHeight: implicitWidth
                                        QQC2.ToolTip.visible: hovered
                                        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                                        QQC2.ToolTip.text: text
                                        Accessible.name: text
                                        onClicked: group.closeTabAsked(tab.model.tabId)
                                    }
                                }

                                // The focused group's shown tab carries the accent line (Kate's active view); the shown
                                // tabs of the other groups are plain.
                                Rectangle {
                                    id: accentLine

                                    objectName: "accentLine"
                                    visible: tab.shown && (group.focused || group.narrow)
                                    anchors.left: parent.left
                                    anchors.right: parent.right
                                    anchors.bottom: parent.bottom
                                    height: 2
                                    color: Kirigami.Theme.highlightColor
                                }
                            }
                        }
                    }

                    // The toolbar takes all the room the tabs leave and keeps its buttons at the right end (Kirigami's own
                    // sizing, as in a page header): sized to its implicit width it never grew for an action that became
                    // visible later (the timer, offered once the chat's answer is in), and the timer went to the menu.
                    Kirigami.ActionToolBar {
                        id: actionBar

                        objectName: "groupToolbar"
                        actions: group.settingsShown && group.settingsPage !== null ? group.settingsPage.actions : chat.actions
                        alignment: Qt.AlignRight
                        visible: (chat.open || group.settingsShown) && !group.viewerShown && !group.searchShown
                        // At least the overflow button stays; the tabs keep room for it, so the actions fold into the overflow menu
                        // before a tab is cut (the tab bar's own minimum), and with no room for either the tabs
                        // scroll.
                        Layout.minimumWidth: group.overflowWidth
                        Layout.fillWidth: true
                    }
                }

                // The status line: today's header content without the title.
                Loader {
                    id: status

                    sourceComponent: chat.titleDelegate
                    active: chat.open && !group.settingsShown && !group.viewerShown && !group.searchShown
                    visible: chat.open && !group.settingsShown && !group.viewerShown && !group.searchShown
                    Layout.fillWidth: true
                    Layout.leftMargin: Kirigami.Units.largeSpacing
                    Layout.rightMargin: Kirigami.Units.largeSpacing
                    Layout.topMargin: Kirigami.Units.smallSpacing
                    Layout.bottomMargin: Kirigami.Units.smallSpacing
                }

                Kirigami.Separator {
                    Layout.fillWidth: true
                }
            }
        }

        // The window's ONE Settings page stands here while the group's active tab is Settings (or its About page).
        FocusScope {
            id: settingsHost

            objectName: "settingsHost-" + group.groupId
            visible: group.settingsShown
            clip: true
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: group.settingsShown ? 1 : 0
            // Escape goes back out of About (when nothing in the page took it).
            Keys.onEscapePressed: event => {
                if (group.settingsPage !== null && group.settingsPage.about !== null) {
                    group.settingsPage.closeAbout();
                    event.accepted = true;
                }
            }
        }

        // The window's ONE details page stands here while the group's active tab is a person's or a group's page.
        FocusScope {
            id: detailsHost

            objectName: "detailsHost-" + group.groupId
            visible: group.detailsShown
            clip: true
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: group.detailsShown ? 1 : 0
        }

        // The window's ONE viewer (a picture, an album or a 3D model) stands here while the group's active tab is the viewer.
        FocusScope {
            id: viewerHost

            objectName: "viewerHost-" + group.groupId
            visible: group.viewerShown
            // (The keyboard the viewer took marks this scope as the group's focus item: a group that gets the keyboard
            // back must not descend into a hidden host.)
            onVisibleChanged: {
                if (!viewerHost.visible) {
                    viewerHost.focus = false;
                }
            }
            clip: true
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: group.viewerShown ? 1 : 0
        }

        // The window's ONE Search tab content stands here while the group's active tab is the Search tab.
        FocusScope {
            id: searchHost

            objectName: "searchHost-" + group.groupId
            visible: group.searchShown
            // (As the viewer's: a hidden host must not keep the group's focus item.)
            onVisibleChanged: {
                if (!searchHost.visible) {
                    searchHost.focus = false;
                }
            }
            clip: true
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: group.searchShown ? 1 : 0
        }

        ChatPage {
            id: chat

            details: group.details
            visible: !group.settingsShown && !group.detailsShown && !group.viewerShown && !group.searchShown
            groupId: group.groupId
            slot: group.slot
            focused: group.focused
            chatModel: App.paneTimeline(group.slot)
            composerModel: App.paneComposer(group.slot)
            Layout.fillWidth: true
            Layout.fillHeight: true
            onArchiveAsked: conv => group.archiveAsked(conv)
            onUnarchiveAsked: conv => group.unarchiveAsked(conv)
            onUntilAsked: (conv, back) => group.untilAsked(conv, back)
            onSearchAsked: group.searchAsked()
            onChooseBesideAsked: group.chooseBesideAsked()
            onSwapChatsAsked: group.swapChatsAsked()
            onCloseChatAsked: group.closeChatAsked()
            onForwardRefused: (count, chatName) => group.forwardRefused(count, chatName)
        }
    }

    // What a dragged tab or list row does on this group (the tab row, the middle, the four sides).
    GroupDrop {
        id: placeDrop

        groupId: group.groupId
        narrow: group.narrow
        mirrored: group.mirrored
        row: tabRow
        tabs: tabsRepeater
        onComposerAsked: group.composerAsked()
    }
}
