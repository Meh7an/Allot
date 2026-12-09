import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents

import "../code/card-view.mjs" as CardView

// A small text button of a card's answer strip, in the Remove button's style.
QQC2.AbstractButton {
    id: button

    required property string answerName
    required property string tip

    implicitWidth: caption.implicitWidth + Kirigami.Units.largeSpacing * 2
    implicitHeight: Kirigami.Units.iconSizes.medium
    focusPolicy: Qt.StrongFocus
    hoverEnabled: true
    padding: 0
    Accessible.name: answerName
    PlasmaComponents.ToolTip.text: tip
    PlasmaComponents.ToolTip.visible: hovered
    PlasmaComponents.ToolTip.delay: Kirigami.Units.toolTipDelay

    Keys.onReturnPressed: clicked()
    Keys.onEnterPressed: clicked()

    background: Rectangle {
        radius: Kirigami.Units.smallSpacing
        color: button.hovered ? CardView.withAlpha(Kirigami.Theme.textColor, 0.1) : "transparent"
        border.width: button.visualFocus ? 2 : 0
        border.color: Kirigami.Theme.focusColor
    }

    contentItem: PlasmaComponents.Label {
        id: caption

        text: button.text
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        Accessible.ignored: true
    }
}
