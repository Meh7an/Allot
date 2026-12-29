import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents

import "../code/card-view.mjs" as CardView

// A text of a job card that a press can act on. It takes the text's own room in the row, and the
// button reaches a little past it, so nothing moves. As plain text it has no tint, no focus and no
// press, but keeps its tooltip.
Item {
    id: cardLink

    required property string text
    required property bool isLink
    // The whole text, which the card may shorten.
    required property string fullText
    // What a press does, for the tooltip and for a screen reader. Asked for on hover and on focus,
    // since the app's window can come and go.
    required property var action
    required property var describe
    property real restOpacity: 1
    property alias font: caption.font
    property alias fullTextFont: fullLine.font

    signal activated()

    implicitWidth: caption.implicitWidth
    implicitHeight: caption.implicitHeight

    QQC2.AbstractButton {
        id: button

        // Only when focus arrives, as for the card's action.
        property string spokenAction: ""
        property string shownAction: ""
        // The tooltip lies over the detail line, where a failure shows its note.
        property bool pressedSinceHover: false

        readonly property bool lit: cardLink.isLink && (hovered || visualFocus)

        x: -leftPadding
        y: -topPadding
        width: Math.min(implicitWidth, cardLink.width + leftPadding + rightPadding)
        height: cardLink.height + topPadding + bottomPadding
        horizontalPadding: Kirigami.Units.smallSpacing
        verticalPadding: Kirigami.Units.smallSpacing / 2
        focusPolicy: cardLink.isLink ? Qt.StrongFocus : Qt.NoFocus
        hoverEnabled: true
        Accessible.role: cardLink.isLink ? Accessible.Button : Accessible.StaticText
        Accessible.name: cardLink.text
        Accessible.description: cardLink.isLink ? spokenAction : ""
        Accessible.ignored: cardLink.text === ""

        onClicked: {
            if (cardLink.isLink) {
                pressedSinceHover = true;
                cardLink.activated();
            }
        }
        onHoveredChanged: {
            pressedSinceHover = false;
            if (hovered && cardLink.isLink) {
                shownAction = cardLink.action();
            }
        }
        onActiveFocusChanged: {
            if (activeFocus) {
                spokenAction = cardLink.describe();
            }
        }
        Keys.onReturnPressed: clicked()
        Keys.onEnterPressed: clicked()

        HoverHandler {
            cursorShape: cardLink.isLink ? Qt.PointingHandCursor : Qt.ArrowCursor
        }

        PlasmaComponents.ToolTip {
            visible: button.hovered && !button.pressedSinceHover && cardLink.fullText !== ""
            delay: Kirigami.Units.toolTipDelay

            contentItem: ColumnLayout {
                spacing: 0

                PlasmaComponents.Label {
                    id: fullLine

                    Layout.maximumWidth: Kirigami.Units.gridUnit * 18
                    text: cardLink.fullText
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                }

                PlasmaComponents.Label {
                    visible: cardLink.isLink
                    text: button.shownAction
                    textFormat: Text.PlainText
                    font: Kirigami.Theme.smallFont
                    opacity: 0.8
                }
            }
        }

        background: Rectangle {
            radius: 3
            color: {
                if (!button.lit && !button.down) {
                    return "transparent";
                }
                return CardView.withAlpha(Kirigami.Theme.highlightColor,
                    button.down ? CardView.LINK_PRESSED_ALPHA : CardView.LINK_HOVER_ALPHA);
            }
            visible: cardLink.isLink
            border.width: button.visualFocus ? 2 : button.lit ? 1 : 0
            border.color: button.visualFocus ? Kirigami.Theme.focusColor
                : Kirigami.Theme.highlightColor
        }

        contentItem: PlasmaComponents.Label {
            id: caption

            text: cardLink.text
            textFormat: Text.PlainText
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
            opacity: button.lit ? 1 : cardLink.restOpacity
            Accessible.ignored: true
        }
    }

    // A text that has just stopped being a link passes the keyboard on to the next control, which
    // shows a ring only if this one did.
    onIsLinkChanged: {
        if (!isLink && button.activeFocus) {
            button.nextItemInFocusChain(true).forceActiveFocus(button.focusReason);
        }
    }
}
