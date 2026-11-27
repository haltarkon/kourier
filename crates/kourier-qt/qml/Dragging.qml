pragma Singleton

import QtQuick

// The window's one carrier of a tab or of a chat dragged from the chat list onto a group of the workbench (L5,
// `PlaceDrag`; null while no chat is open): the drag handlers of a tab and of a list row start, move and end a drag on
// it, and the groups' drop areas (`GroupDrop`) take it.
QtObject {
    property var carrier: null
}
