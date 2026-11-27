pragma Singleton

import QtQuick

// The icons of the actions whose picture messengers agree on and the icon theme lacks or draws
// otherwise, by what the action does (notes: research/message-action-icons.md). `kourier-*` are
// Kourier's own drawings in Breeze's line weight, one per size (`icons/breeze/actions/16` and
// `/22`), found by name as a folder of the Breeze theme or through the fallback search path
// (`kde::apply_defaults`): a theme that has the name wins, and KDE's icon loader recolours them
// with the colour scheme like Breeze's own. The other actions (react, edit, copy, pin, delete,
// attach, send, search, …) use the theme's names directly.
QtObject {
    // Right to left, the arrows point the other way (as `go-previous` / `go-next` do).
    readonly property bool mirrored: Qt.application.layoutDirection === Qt.RightToLeft

    // The curved arrow every messenger draws, not Breeze's envelope or its straight back arrow.
    readonly property string reply: mirrored ? "kourier-forward" : "kourier-reply"
    readonly property string forward: mirrored ? "kourier-reply" : "kourier-forward"
    // A check in a circle (a message to pick), filled when it is picked.
    readonly property string select: "kourier-select"
    readonly property string deselect: "kourier-deselect"
    // A box with an arrow into it or out of it, not the theme's "add to a zip file".
    readonly property string archive: "kourier-archive"
    readonly property string unarchive: "kourier-unarchive"
    // A speech bubble with a dot, and the same bubble without it, not mail's envelopes.
    readonly property string markUnread: "kourier-mark-unread"
    readonly property string markRead: "kourier-mark-read"
    // An arrow into a tray, not a floppy disk: a file from a message is saved like a download.
    readonly property string save: "download"
    // A bell, crossed out while the chat is muted, everywhere (not a speaker).
    readonly property string mute: "notifications-disabled"
    readonly property string unmute: "notifications"
    // Opens the chat with a person: a speech bubble, not a new mail.
    readonly property string message: "dialog-messages"
}
