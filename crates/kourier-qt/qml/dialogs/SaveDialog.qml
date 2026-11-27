import QtQuick
import QtQuick.Dialogs
import app.kourier

// The "Save As" dialog (the KDE dialog or the portal through the platform theme), loaded by URL
// on first use like the attachment picker. One file: `suggested` is the whole `file:` URL it starts
// at (the start folder and the offered name, built in Rust, never joined here), the dialog's own
// question about replacing. Only "Save as Markdown…" sets `message` (the message it saves, instead of
// `attachments`; -1 the selection), a `heading` for the title and a name filter (`filters`); the
// dialog adds no suffix (Rust adds `.md` to a name with no extension and then never replaces).
// `folder`: it picks one folder instead ("Save All…");
// `startFolder` is where it starts. `picked` carries the file's or the folder's URL; `attachments`
// says which files that answer is for.
//
// A window test replaces this file with a stand-in that has the same properties and signals (the
// native dialog cannot be driven offscreen): the window loads whatever `App.saveDialogSource()`
// names, which a debug build lets the environment choose.
Item {
    id: root

    property bool folder: false
    property url suggested
    property url startFolder
    // The attachments (their numbers) this dialog was opened for: its answer saves these.
    property var attachments: []
    // "Save as Markdown…": the message this dialog was opened for (0: none), its title and its name
    // filter.
    property real message: 0
    property string heading: ""
    property var filters: []
    // The dialog opens as soon as it exists.
    property bool autoOpen: true

    signal picked(url target)
    signal closed

    FileDialog {
        id: fileDialog
        title: root.heading !== "" ? root.heading : L10n.i18nc("@title:window", "Save As")
        fileMode: FileDialog.SaveFile
        nameFilters: root.filters
        currentFile: root.suggested
        onAccepted: {
            root.picked(fileDialog.selectedFile);
            root.closed();
        }
        onRejected: root.closed()
    }

    FolderDialog {
        id: folderDialog
        title: L10n.i18nc("@title:window", "Save All")
        currentFolder: root.startFolder
        onAccepted: {
            root.picked(folderDialog.selectedFolder);
            root.closed();
        }
        onRejected: root.closed()
    }

    Component.onCompleted: {
        if (!root.autoOpen) {
            return;
        }
        if (root.folder) {
            folderDialog.open();
        } else {
            fileDialog.open();
        }
    }
}
