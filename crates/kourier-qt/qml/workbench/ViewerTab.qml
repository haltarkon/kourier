pragma ComponentBehavior: Bound

import QtQuick
import app.kourier

// The window's ONE viewer tab (L8a, design §1: [Q4] "In the same group", [Q8] "Tab + Full Window key", [Q9] "Also a tab"):
// a picture, an album or a 3D model as a preview tab right after the tab it was opened from. The layout (`App.layout.viewer*`)
// holds the tab; this object holds what the layout does not: the viewer ITEM (a `ViewerFrame`: the picture viewer, the 3D
// viewer or its still; made by the window, one at a time), Full Window, and where the keyboard goes back to. The item is
// placed into the page area of the group that shows the tab (`MainWindow.placeViewer` -> `place`), or, in Full Window, into
// the window's top layer. Every function is short on purpose (qmllint).
QtObject {
    id: root

    // The window, for `fillHost`, the group that shows the tab and the keyboard.
    required property var win
    // Where the window's top layer is (Full Window).
    required property Item fullHost
    // The viewer item now (null: no viewer).
    property var item: null
    // The item stands over the whole window (Full Window; not saved).
    property bool full: false
    // The item that had the keyboard before the open: Back returns it there (the row in the timeline, a square, the
    // composer).
    property var opener: null
    // A return of the keyboard is pending for this token; a new open or a close changes it, which drops the old one.
    property int token: 0

    function inside(x: var, ancestor: var): bool {
        for (let i = x; i; i = i.parent) {
            if (i === ancestor) {
                return true;
            }
        }
        return false;
    }

    // `viewer` (a made item) becomes the tab's content: the previous item ends (the layout keeps ONE tab), the layout opens
    // the tab after the shown tab of the focused group (a preview, the origin pinned), the item is placed and takes the
    // keyboard.
    function begin(viewer: var, title: string, icon: string, message: real, attachment: real): void {
        ++root.token;
        const focus = root.win.activeFocusItem;
        if (focus !== null && (root.item === null || !root.inside(focus, root.item))) {
            root.opener = focus;
        }
        const old = root.item;
        root.item = viewer;
        viewer.hosted = true;
        viewer.closeRequested.connect(root.close);
        viewer.leaveRequested.connect(root.back);
        viewer.fullWindowRequested.connect(root.toggleFull);
        viewer.open();
        if (old !== null) {
            old.finish();
        }
        App.layout.openViewer(message, attachment, title, icon);
        root.place();
        viewer.grab();
        const t = root.token;
        Qt.callLater(() => root.regrab(t));
    }

    // The keyboard is the viewer's once the layout's change has been carried out (the group that became the focused one
    // asks for its composer's keyboard).
    function regrab(t: int): void {
        if (t === root.token && root.item !== null && (root.full || App.layout.viewerShown)) {
            root.item.grab();
        }
    }

    // The item goes into the page area of the group that shows the tab (or Full Window's layer); an item no group shows is
    // hidden and parked under the window's content.
    function place(): void {
        const item = root.item;
        if (item === null) {
            return;
        }
        if (root.full && App.layout.hasViewer) {
            item.fullWindow = true;
            root.win.fillHost(item, root.fullHost, true);
            return;
        }
        item.fullWindow = false;
        const view = root.win.viewerView();
        if (view === null) {
            if (item.activeFocus) {
                root.win.contentItem.forceActiveFocus();
            }
            item.parent = root.win.contentItem;
            item.visible = false;
            return;
        }
        root.win.fillHost(item, view.viewerHost, true);
    }

    // The toolbar's button and F11.
    function toggleFull(): void {
        if (root.item === null || !App.layout.hasViewer) {
            return;
        }
        root.full = !root.full;
        root.place();
        root.item.grab();
    }

    // Escape, Back, a click beside the picture: out of Full Window first, then the tab it came from.
    function back(): void {
        if (root.full) {
            root.toggleFull();
            return;
        }
        ++root.token;
        App.layout.viewerBack();
        // (A tab that stays as a tab, pinned, is still there: the keyboard goes back by hand; a closed one did it in `gone`.)
        if (App.layout.hasViewer) {
            root.returnFocus();
        }
    }

    // The tab's close button, Ctrl+W.
    function close(): void {
        App.layout.closeViewer();
    }

    // The layout has no viewer tab any more (any close, the message gone, the chat gone): the item ends, the query of a
    // gallery square's viewer with it (the item's own `onClosed`), and the keyboard goes back where it was.
    function gone(): void {
        root.full = false;
        const item = root.item;
        root.item = null;
        if (item !== null) {
            item.finish();
        }
        root.returnFocus();
    }

    // The keyboard goes back to what had it before the open, once the page under has taken its place again; else to the
    // window's own choice (the shown chat's composer).
    function returnFocus(): void {
        const t = ++root.token;
        Qt.callLater(() => root.returned(t));
    }

    function returned(t: int): void {
        if (t !== root.token) {
            return;
        }
        const o = root.opener;
        root.opener = null;
        // (A click on a picture that took no keyboard focus leaves the page or the window as "the item with the
        // keyboard": that is no place to give it back to; the shown chat's composer is.)
        const usable = o !== null && o.visible && o !== root.win.workbench && o !== root.win.contentItem;
        if (usable && !(root.win.inOverlay(root.win.activeFocusItem))) {
            o.forceActiveFocus(Qt.OtherFocusReason);
        } else {
            root.win.focusActiveComposer();
        }
    }
}
