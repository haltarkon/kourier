import QtQuick
import QtQuick.Controls as QQC2
import app.kourier

// The toolbar button of the viewers that lifts the viewer over the whole window and puts it back (F11).
QQC2.ToolButton {
    id: root

    // The viewer stands over the whole window now.
    property bool full: false

    objectName: "viewerFullWindow"
    focusPolicy: Qt.NoFocus
    icon.name: root.full ? "view-restore" : "view-fullscreen"
    text: root.full ? L10n.i18nc("@action:button", "Leave Full Window") : L10n.i18nc("@action:button", "Full Window")
    display: QQC2.AbstractButton.IconOnly
    QQC2.ToolTip.visible: hovered
    QQC2.ToolTip.text: root.full ? L10n.i18nc("@info:tooltip", "Leave Full Window (F11)") : L10n.i18nc("@info:tooltip", "Full Window (F11)")
}
