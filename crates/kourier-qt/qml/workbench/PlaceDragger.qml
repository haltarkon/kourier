import QtQuick
import app.kourier

// The drag of a tab or of a chat's list row (L5): a mouse or touchpad press that moves past the platform's start distance
// starts a drag on the window's carrier (`Dragging.carrier`, `PlaceDrag`); a press that ends before it is the item's
// own click. It takes over from the item's press, as the message drag does, and holds nothing of what is dragged but
// the id and the title the card shows.
DragHandler {
    id: dragger

    // "tab" or "chat"; `ident` the tab's or the conversation's id; for a tab, where it stands now.
    property string kind: "tab"
    property real ident: 0
    property string title: ""
    property int fromGroup: 0
    property int fromIndex: -1
    // The handler's grab was taken (`canceled` comes after `active` turns false): no drop.
    property bool lost: false

    function begin(): void {
        dragger.lost = false;
        Dragging.carrier?.start(dragger.kind, dragger.ident, dragger.title, dragger.fromGroup, dragger.fromIndex, dragger.centroid.scenePosition);
    }
    function end(): void {
        Dragging.carrier?.finish(!dragger.lost);
        dragger.lost = false;
    }

    target: null
    acceptedButtons: Qt.LeftButton
    acceptedModifiers: Qt.NoModifier
    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
    grabPermissions: PointerHandler.CanTakeOverFromAnything | PointerHandler.ApprovesCancellation
    onActiveChanged: {
        if (dragger.active) {
            dragger.begin();
        } else {
            // (`canceled` follows `active`: the end waits for it.)
            Qt.callLater(dragger.end);
        }
    }
    onCanceled: dragger.lost = true
    onCentroidChanged: {
        if (dragger.active) {
            Dragging.carrier?.move(dragger.centroid.scenePosition);
        }
    }
    // The item went while the drag ran (its row was made again): the drag ends, nothing dropped.
    Component.onDestruction: {
        if (dragger.active) {
            Dragging.carrier?.finish(false);
        }
    }
}
