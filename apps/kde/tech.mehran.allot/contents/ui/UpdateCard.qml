import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

// The Service page's update card: the newest release, when it was last checked, why a check or an
// update failed, what `allot update` had to say about this panel, and Update and Check Now. The
// widget never downloads or installs; it only asks allotd to.
SettingsSection {
    id: card

    property var host: null
    readonly property var view: {
        card.host.revision;
        return card.host.model === null ? null : card.host.model.updateCard;
    }

    title: "Update"
    visible: card.view !== null && card.view.title !== ""

    QQC2.Label {
        Layout.fillWidth: true
        text: card.view === null ? "" : card.view.title
        font.weight: Font.DemiBold
        wrapMode: Text.Wrap
    }

    QQC2.Label {
        Layout.fillWidth: true
        visible: text !== ""
        text: card.view === null ? "" : card.view.detail
        color: card.view !== null && card.view.failed ? Kirigami.Theme.negativeTextColor
            : Kirigami.Theme.textColor
        wrapMode: Text.Wrap
    }

    QQC2.Label {
        Layout.fillWidth: true
        visible: text !== ""
        text: card.view === null ? "" : card.view.checked
        font: Kirigami.Theme.smallFont
        wrapMode: Text.Wrap
    }

    QQC2.Label {
        Layout.fillWidth: true
        visible: text !== ""
        text: card.view === null ? "" : card.view.notes.join("\n")
        wrapMode: Text.Wrap
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing * 2

        QQC2.Button {
            visible: card.view !== null && card.view.updateText !== ""
            enabled: card.view !== null && card.view.canUpdate
            text: card.view === null ? "" : card.view.updateText
            onClicked: card.host.model.pressUpdate()
        }

        QQC2.Button {
            visible: card.view !== null && card.view.checkText !== ""
            enabled: card.view !== null && card.view.canCheck
            text: card.view === null ? "" : card.view.checkText
            onClicked: card.host.model.pressCheck()
        }
    }
}
