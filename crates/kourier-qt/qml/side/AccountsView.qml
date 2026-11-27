pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import app.kourier

// The side area's Accounts view (L6b, [Q5]): the accounts panel in the place of the chat list. A plain click on an
// account or on "All Chats" shows its chats and the side area goes back to Chats (`picked`); Shift+click, Ctrl+click,
// Ctrl+Space and the box add or remove an account and stay here (`AccountsPanel`).
Rectangle {
    id: view

    required property Kirigami.ApplicationWindow window
    // The height of the page toolbar's band (the title's).
    property real headerHeight: Kirigami.Units.gridUnit * 2.5

    signal picked
    signal addAccount

    readonly property alias panel: panel
    color: Kirigami.Theme.backgroundColor
    Kirigami.Theme.colorSet: Kirigami.Theme.View
    Kirigami.Theme.inherit: false
    Accessible.role: Accessible.Pane
    Accessible.name: L10n.i18nc("@title:window accessible, the side area's list of accounts", "Accounts")

    Rectangle {
        id: band
        width: parent.width
        height: view.headerHeight
        color: Kirigami.Theme.backgroundColor
        Kirigami.Heading {
            anchors.verticalCenter: parent.verticalCenter
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: Kirigami.Units.largeSpacing
            anchors.rightMargin: Kirigami.Units.largeSpacing
            level: 3
            text: L10n.i18nc("@title", "Accounts")
            elide: Text.ElideRight
        }
        Kirigami.Separator {
            anchors.bottom: parent.bottom
            width: parent.width
        }
    }

    QQC2.ScrollView {
        anchors.top: band.bottom
        anchors.bottom: parent.bottom
        width: parent.width
        contentWidth: availableWidth

        AccountsPanel {
            id: panel
            width: parent.width
            window: view.window
            onPicked: view.picked()
            onAddAccount: view.addAccount()
        }
    }
}
