import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents

import "../code/card-view.mjs" as CardView

// One job's card: the session strip, the job row, the stepper and the edge bar.
Rectangle {
    id: cardView

    required property var job
    required property var appIcon
    required property bool animate
    property var widget: null

    readonly property var card: job.card
    readonly property bool dark: CardView.isDark(Kirigami.Theme.backgroundColor)
    readonly property color benchmarkColor: CardView.benchmarkColor(dark)
    readonly property real endedOpacity: card.isEnded ? CardView.ENDED_OPACITY : 1
    readonly property int tileSize: Kirigami.Units.iconSizes.small + Kirigami.Units.smallSpacing
    readonly property int rowGap: Kirigami.Units.largeSpacing
    readonly property int rowLeft: Kirigami.Units.largeSpacing + Kirigami.Units.smallSpacing
    readonly property int innerRadius: radius - border.width
    readonly property url resizeIcon: Qt.resolvedUrl("../icons/" + CardView.RESIZE_ICON_FILE)
    readonly property bool hasNote: job.note !== ""
    readonly property string detailIcon: hasNote ? "note" : card.icon

    function press() {
        switch (card.action) {
        case "kill":
        case "confirm":
            widget.pressKill(job.id);
            break;
        case "remove":
            widget.pressRemove(job.id);
            break;
        }
    }

    implicitHeight: body.implicitHeight + border.width * 2
    radius: Kirigami.Units.smallSpacing * 1.5
    color: CardView.withAlpha(Kirigami.Theme.textColor, 0.04)
    border.width: 1
    border.color: CardView.edgeColor(Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor, 0.14)

    // From whichever of the card's controls has the focus.
    Keys.onPressed: (event) => {
        if (event.key === Qt.Key_Menu
                || (event.key === Qt.Key_F10 && event.modifiers === Qt.ShiftModifier)) {
            menu.openBelow(cardView.Window.window.activeFocusItem);
            event.accepted = true;
        }
    }

    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: (point) => menu.openAt(cardView, point.position.x, point.position.y)
    }

    JobMenu {
        id: menu

        job: cardView.job
        widget: cardView.widget
        onCopyRequested: (text) => {
            clipboard.text = text;
            clipboard.selectAll();
            clipboard.copy();
        }
    }

    // QML reaches the clipboard only through a text field.
    TextEdit {
        id: clipboard

        visible: false
        textFormat: TextEdit.PlainText
    }

    ColumnLayout {
        id: body

        x: cardView.border.width
        y: cardView.border.width
        width: parent.width - cardView.border.width * 2
        spacing: 0

        Item {
            Layout.fillWidth: true
            implicitHeight: stripLine.implicitHeight + Kirigami.Units.smallSpacing * 2

            // Only the top of this taller rectangle shows, which rounds the strip's top corners.
            Item {
                anchors.fill: parent
                clip: true

                Rectangle {
                    width: parent.width
                    height: parent.height + cardView.radius * 2
                    radius: cardView.innerRadius
                    color: CardView.withAlpha(Kirigami.Theme.textColor, 0.07)
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: cardView.border.color
            }

            RowLayout {
                id: stripLine

                anchors.verticalCenter: parent.verticalCenter
                x: cardView.rowLeft
                width: parent.width - cardView.rowLeft * 2
                spacing: cardView.rowGap

                PlasmaComponents.Label {
                    text: cardView.job.session.shortId
                    font.family: Kirigami.Theme.fixedWidthFont.family
                    font.pointSize: Kirigami.Theme.smallFont.pointSize
                }

                CardLink {
                    Layout.fillWidth: true
                    text: cardView.job.session.project
                    isLink: cardView.job.links.folder
                    fullText: cardView.job.session.projectPath
                    action: () => CardView.OPEN_FOLDER
                    describe: () => cardView.widget.folderDescription(
                        cardView.job.session.projectPath)
                    restOpacity: 0.8
                    font: Kirigami.Theme.smallFont
                    onActivated: cardView.widget.pressOpenFolder(cardView.job.id)
                }

                PlasmaComponents.Label {
                    visible: text !== ""
                    text: cardView.job.session.usage
                    font.pointSize: Kirigami.Theme.smallFont.pointSize
                    font.features: { "tnum": 1 }
                    opacity: 0.8
                }

                Kirigami.Icon {
                    visible: cardView.job.session.gaps !== ""
                    implicitWidth: Kirigami.Units.iconSizes.small * 0.75
                    implicitHeight: Kirigami.Units.iconSizes.small * 0.75
                    source: "dialog-warning-symbolic"
                    isMask: true
                    color: Kirigami.Theme.neutralTextColor
                    Accessible.role: Accessible.StaticText
                    Accessible.name: cardView.job.session.gaps
                    PlasmaComponents.ToolTip.text: cardView.job.session.gaps
                    PlasmaComponents.ToolTip.visible: gapHover.hovered

                    HoverHandler {
                        id: gapHover
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: Kirigami.Units.smallSpacing
            Layout.leftMargin: cardView.rowLeft
            Layout.rightMargin: Kirigami.Units.smallSpacing
            Layout.minimumHeight: Kirigami.Units.iconSizes.medium
            spacing: cardView.rowGap

            Rectangle {
                implicitWidth: cardView.tileSize
                implicitHeight: cardView.tileSize
                radius: Kirigami.Units.smallSpacing
                opacity: cardView.endedOpacity
                color: cardView.card.isQueued ? "transparent"
                    : CardView.withAlpha(Kirigami.Theme.textColor, 0.07)
                border.width: cardView.card.isQueued ? 1 : 0
                border.color: CardView.edgeColor(Kirigami.Theme.textColor,
                    Kirigami.Theme.backgroundColor, 0.3)

                Kirigami.Icon {
                    anchors.centerIn: parent
                    implicitWidth: Kirigami.Units.iconSizes.small
                    implicitHeight: Kirigami.Units.iconSizes.small
                    visible: cardView.appIcon !== null
                    source: cardView.appIcon ?? ""
                }

                PlasmaComponents.Label {
                    anchors.centerIn: parent
                    visible: cardView.appIcon === null
                    text: cardView.card.tile
                    font.family: Kirigami.Theme.fixedWidthFont.family
                    font.pointSize: Math.max(6, Kirigami.Theme.smallFont.pointSize - 1)
                    font.weight: Font.DemiBold
                    Accessible.ignored: true
                }
            }

            CardLink {
                Layout.fillWidth: true
                text: cardView.job.command
                isLink: cardView.job.links.command
                fullText: cardView.job.command
                action: () => CardView.showText(cardView.widget.appName(cardView.job.id))
                describe: action
                restOpacity: cardView.endedOpacity
                font.family: Kirigami.Theme.fixedWidthFont.family
                font.strikeout: cardView.card.isStruck
                fullTextFont.family: Kirigami.Theme.fixedWidthFont.family
                onActivated: cardView.widget.pressShow(cardView.job.id)
            }

            Rectangle {
                implicitWidth: chipLine.implicitWidth + Kirigami.Units.largeSpacing * 2
                implicitHeight: Math.max(Kirigami.Units.iconSizes.small,
                    chipLine.implicitHeight) + Kirigami.Units.smallSpacing / 2
                radius: height / 2
                opacity: cardView.endedOpacity
                color: cardView.card.isBenchmark ? cardView.benchmarkColor
                    : CardView.withAlpha(Kirigami.Theme.textColor, 0.09)
                PlasmaComponents.ToolTip.text: cardView.card.chipTooltip
                PlasmaComponents.ToolTip.visible: chipHover.hovered

                HoverHandler {
                    id: chipHover
                }

                RowLayout {
                    id: chipLine

                    readonly property color ink: cardView.card.isBenchmark
                        ? CardView.benchmarkInk(cardView.dark) : Kirigami.Theme.textColor

                    anchors.centerIn: parent
                    spacing: Kirigami.Units.smallSpacing

                    Kirigami.Icon {
                        visible: cardView.card.isBenchmark
                        implicitWidth: Kirigami.Units.iconSizes.small - Kirigami.Units.smallSpacing
                        implicitHeight: implicitWidth
                        source: CardView.TIMER_ICON
                        isMask: true
                        color: chipLine.ink
                    }

                    PlasmaComponents.Label {
                        text: cardView.card.chip
                        font: Kirigami.Theme.smallFont
                        color: chipLine.ink
                    }
                }
            }

            // The Auto chip of an automatic lease, in the class chip's own look.
            Rectangle {
                visible: cardView.card.isAutomatic
                implicitWidth: autoLine.implicitWidth + Kirigami.Units.largeSpacing * 2
                implicitHeight: Math.max(Kirigami.Units.iconSizes.small,
                    autoLine.implicitHeight) + Kirigami.Units.smallSpacing / 2
                radius: height / 2
                opacity: cardView.endedOpacity
                color: CardView.withAlpha(Kirigami.Theme.textColor, 0.09)
                Accessible.role: Accessible.StaticText
                Accessible.name: CardView.AUTO_NAME
                PlasmaComponents.ToolTip.text: CardView.AUTO_TOOLTIP
                PlasmaComponents.ToolTip.visible: autoHover.hovered

                HoverHandler {
                    id: autoHover
                }

                PlasmaComponents.Label {
                    id: autoLine

                    anchors.centerIn: parent
                    text: CardView.AUTO_CHIP
                    font: Kirigami.Theme.smallFont
                }
            }

            CardAction {
                shownAction: cardView.card.action
                actionName: cardView.card.actionName
                animate: cardView.animate
                describe: () => CardView.cardDescription(cardView.job)
                onClicked: cardView.press()
                onFocusLeftConfirm: cardView.widget.cancelConfirm(cardView.job.id)
                onEscapedConfirm: cardView.widget.cancelConfirms()
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: cardView.rowLeft + cardView.tileSize + cardView.rowGap
            Layout.rightMargin: cardView.rowGap
            spacing: cardView.rowGap

            Kirigami.Icon {
                Layout.alignment: Qt.AlignTop
                visible: cardView.detailIcon !== "none"
                implicitWidth: Kirigami.Units.iconSizes.small - Kirigami.Units.smallSpacing / 2
                implicitHeight: implicitWidth
                source: {
                    switch (cardView.detailIcon) {
                    case "note":
                        return CardView.NOTE_ICON;
                    case "check":
                        return CardView.CHECK_ICON;
                    case "resize":
                        return cardView.resizeIcon;
                    default:
                        return CardView.TIMER_ICON;
                    }
                }
                isMask: true
                color: {
                    switch (cardView.detailIcon) {
                    case "note":
                        return Kirigami.Theme.neutralTextColor;
                    case "check":
                        return Kirigami.Theme.positiveTextColor;
                    case "resize":
                        return CardView.withAlpha(Kirigami.Theme.textColor, 0.8);
                    default:
                        return cardView.benchmarkColor;
                    }
                }
            }

            // A failed link's note takes the detail line's place.
            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: cardView.hasNote
                text: cardView.job.note
                textFormat: Text.PlainText
                font: Kirigami.Theme.smallFont
                wrapMode: Text.Wrap
            }

            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: !cardView.hasNote
                text: CardView.detailMarkup(cardView.card)
                textFormat: Text.StyledText
                font: Kirigami.Theme.smallFont
                wrapMode: CardView.detailWraps(cardView.card) ? Text.Wrap : Text.NoWrap
                elide: CardView.detailWraps(cardView.card) ? Text.ElideNone : Text.ElideRight
                color: cardView.card.detailIsDanger ? Kirigami.Theme.negativeTextColor
                    : Kirigami.Theme.textColor
                opacity: cardView.card.detailIsDanger || cardView.card.strong !== "" ? 1 : 0.8
                PlasmaComponents.ToolTip.text: cardView.card.detailTooltip
                PlasmaComponents.ToolTip.visible: detailHover.hovered
                    && cardView.card.detailTooltip !== ""

                HoverHandler {
                    id: detailHover
                }
            }

            PlasmaComponents.Label {
                Layout.alignment: Qt.AlignTop
                visible: text !== ""
                text: cardView.card.time
                font.pointSize: Kirigami.Theme.smallFont.pointSize
                font.features: { "tnum": 1 }
                color: cardView.card.timeIsWarning ? Kirigami.Theme.neutralTextColor
                    : Kirigami.Theme.textColor
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: Kirigami.Units.smallSpacing / 2
            Layout.leftMargin: cardView.rowLeft + cardView.tileSize + cardView.rowGap
                - Kirigami.Units.largeSpacing
            Layout.rightMargin: cardView.rowGap
            visible: cardView.card.answers !== null
            spacing: Kirigami.Units.smallSpacing

            AnswerButton {
                readonly property var more: cardView.card.answers?.more ?? null

                visible: more !== null
                text: more?.label ?? ""
                answerName: more?.name ?? ""
                tip: more?.tooltip ?? ""
                onClicked: cardView.widget.pressAnswer(cardView.job.id, "more")
            }

            AnswerButton {
                readonly property var keep: cardView.card.answers?.keep ?? null

                text: keep?.label ?? ""
                answerName: keep?.name ?? ""
                tip: keep?.tooltip ?? ""
                onClicked: cardView.widget.pressAnswer(cardView.job.id, "keep")
            }

            AnswerButton {
                readonly property var pin: cardView.card.answers?.pin ?? null

                text: pin?.label ?? ""
                answerName: pin?.name ?? ""
                tip: pin?.tooltip ?? ""
                onClicked: cardView.widget.pressAnswer(cardView.job.id, "pin")
            }

            Item {
                Layout.fillWidth: true
            }
        }

        Stepper {
            Layout.fillWidth: true
            Layout.topMargin: cardView.rowGap
            Layout.leftMargin: cardView.rowLeft + cardView.tileSize + cardView.rowGap
            Layout.rightMargin: cardView.rowGap
            visible: cardView.card.steps !== null
            steps: cardView.card.steps
            color: cardView.benchmarkColor
            animate: cardView.animate
        }

        Item {
            implicitHeight: Kirigami.Units.smallSpacing * 2.5
        }
    }

    EdgeBar {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: cardView.border.width
        tone: cardView.card.barTone
        fraction: cardView.card.barFraction
        radius: cardView.innerRadius
        animate: cardView.animate
    }
}
