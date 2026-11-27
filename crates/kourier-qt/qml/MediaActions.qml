pragma Singleton

import QtQuick

// What media blocks deep in the timeline ask the window to do: show a picture in the viewer,
// or open a file with another application after the user confirmed (§8.6, §9.4).
QtObject {
    // Show `url` (a full-size `image://kourier/att/…`, or for animated media the attachment
    // only) in the image viewer; `media` = opening it in another application from there needs
    // no confirmation. `message`: the message it belongs to (0 when it has none): the viewer
    // then follows that message's row.
    signal viewRequested(real attachment, string url, bool animated, bool media, real message)
    // Show the pictures of an album in the viewer, starting at `index`. Each of `items` has
    // `attachment`, `url` (full size), `animated`, `media`, `kind`, `state`, `progress` and
    // `placeholder`; `message` is the message they belong to (0 for none).
    signal albumRequested(var items, int index, real message)
    // Show the picture `attachment` of `message` in the viewer, starting with the rows of the gallery
    // slot `slot` ("group", "person" or "media": the squares of "Media and Files"): the viewer then
    // reads the whole album of that message with a query of its own (`App.showGalleryViewer`) and
    // follows the message, not the slot's rows and not the open timeline (the message may belong to
    // another chat).
    signal galleryRequested(string slot, real attachment, real message)
    // Open a downloaded file with the desktop's default application; `media` = a well-known
    // picture, sound or video type (no confirmation), else the window asks first.
    signal openRequested(real attachment, string name, bool media)
    // Open the 3D viewer on the model `attachment` (`name` for the header; `save`: the core lists it
    // among the ones it may save; `tint`: its still is a shade picture the model colour tints).
    signal modelRequested(real attachment, string name, bool save, bool tint)
    // Open the 3D model `attachment` in the slicer `slicerId` (a table id, or "other" for the
    // desktop's chooser); the window asks "Open This File?" first.
    signal slicerRequested(real attachment, string name, string slicerId)
    // Save these attachments (their numbers) to a folder: one asks where, several ask for a folder
    // (the window asks, `App.askSave` / `App.saveAll`); only ones the core listed as savable.
    signal saveRequested(var attachments)
    // Save the text of this message as a Markdown file (the window asks `App.askMarkdown` for the name,
    // opens the save dialog and hands the answer to `App.saveMarkdown`); only for a message whose
    // row offers it.
    signal saveMarkdownRequested(real message)

    // The selection bar's Save as Markdown…: the window guards, then asks `chatModel` (the bar's
    // timeline model) with `saveSelectedMarkdown()` and expects the answer as message number -1 of
    // the dialog.
    signal saveSelectionMarkdownRequested(var chatModel)

    function saveSelectionMarkdown(chatModel: var): void {
        saveSelectionMarkdownRequested(chatModel);
    }

    function saveMarkdown(message: real): void {
        saveMarkdownRequested(message);
    }

    function view(attachment: real, url: string, animated: bool, media: bool, message: real): void {
        viewRequested(attachment, url, animated, media, message);
    }

    function viewModel(attachment: real, name: string, save: bool, tint: bool): void {
        modelRequested(attachment, name, save, tint);
    }

    function openInSlicer(attachment: real, name: string, slicerId: string): void {
        slicerRequested(attachment, name, slicerId);
    }

    function viewGallery(slot: string, attachment: real, message: real): void {
        galleryRequested(slot, attachment, message);
    }

    function viewAlbum(items: var, index: int, message: real): void {
        albumRequested(items, index, message);
    }

    // The note of an attachment the user's phone was asked to upload again and did not
    // ("noanswer", "nomessage", "nofile"); "" for any other state. While asking, the block says
    // "Asking your phone…" itself.
    function askNote(state: string): string {
        switch (state) {
        case "noanswer":
            return L10n.i18nc("@info", "Your phone did not answer. Open Signal on your phone and try again.");
        case "nomessage":
            return L10n.i18nc("@info", "Your phone no longer has this message.");
        case "nofile":
            return L10n.i18nc("@info", "Not on your phone either.");
        default:
            return "";
        }
    }

    // The same endings in a few words, for a pill on a picture or a small tile that cuts what
    // does not fit (the whole sentence is its tooltip and its accessible description); ""
    // for any other state.
    function askShortNote(state: string): string {
        switch (state) {
        case "noanswer":
            return L10n.i18nc("@info", "No answer from your phone");
        case "nomessage":
        case "nofile":
            return L10n.i18nc("@info", "Not on your phone");
        default:
            return "";
        }
    }

    function open(attachment: real, name: string, media: bool): void {
        openRequested(attachment, name, media);
    }

    function save(attachments: var): void {
        saveRequested(attachments);
    }
}
