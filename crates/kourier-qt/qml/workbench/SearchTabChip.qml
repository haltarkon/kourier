import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The chip of a one-chat search in the Search tab (L8b): the chat's picture, "In: <name>" and an X that goes back to every chat.
// The side area's own chip is the list page's (`ConversationListPage.qml`); the two look alike.
Item {
    id: root

    property string title: ""
    property string avatar: ""
    property bool self: false
    signal removeAsked

    objectName: "tab-search-chip"
    implicitWidth: row.implicitWidth + Kirigami.Units.smallSpacing * 2
    Accessible.role: Accessible.StaticText
    Accessible.name: L10n.i18nc("@info:status, the search is limited to this chat, %1 the chat's name", "In: %1", Style.unmarked(root.title))

    Rectangle {
        anchors.fill: parent
        radius: Kirigami.Units.cornerRadius
        color: Kirigami.Theme.backgroundColor
        border.width: 1
        border.color: Style.frame(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, Kirigami.Theme.frameContrast)
    }
    RowLayout {
        id: row

        anchors.fill: parent
        anchors.leftMargin: Kirigami.Units.smallSpacing
        anchors.rightMargin: Kirigami.Units.smallSpacing
        spacing: Kirigami.Units.smallSpacing

        Avatar {
            name: root.title
            source: root.avatar
            selfChat: root.self
            implicitWidth: label.implicitHeight
            implicitHeight: label.implicitHeight
            Layout.preferredWidth: label.implicitHeight
            Layout.preferredHeight: label.implicitHeight
            Layout.alignment: Qt.AlignVCenter
        }
        QQC2.Label {
            id: label

            objectName: "tab-search-chip-label"
            text: L10n.i18nc("@info:status, the search is limited to this chat, %1 the chat's name", "In: %1", Style.plain(root.title))
            textFormat: Text.PlainText
            color: Style.readable(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor)
            elide: Text.ElideRight
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.alignment: Qt.AlignVCenter
        }
        QQC2.ToolButton {
            id: x

            objectName: "tab-search-chip-x"
            icon.name: "dialog-close"
            display: QQC2.AbstractButton.IconOnly
            focusPolicy: Qt.TabFocus
            padding: 0
            implicitWidth: Kirigami.Units.iconSizes.small + Kirigami.Units.smallSpacing
            implicitHeight: implicitWidth
            Layout.alignment: Qt.AlignVCenter
            text: L10n.i18nc("@action:button", "Search All Chats")
            Accessible.name: x.text
            QQC2.ToolTip.visible: x.hovered
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            QQC2.ToolTip.text: x.text
            onClicked: root.removeAsked()
        }
    }
}
