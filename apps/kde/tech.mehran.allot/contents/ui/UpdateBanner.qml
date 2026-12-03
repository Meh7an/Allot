import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents

import "../code/card-view.mjs" as CardView

// The update banner above the list: a release is out, installing or not installed, with Update and
// Check Now, and what `allot update` left to say about this panel. It is quiet, in the theme's
// highlight colour, except for an update that did not finish, which is red like the service
// banner. It folds with the rows' motion.
Item {
    id: block

    required property var update
    required property bool animate
    required property var widget

    readonly property int margin: Kirigami.Units.smallSpacing
    readonly property bool failed: block.shownUpdate.failed
    readonly property color accent: block.failed ? Kirigami.Theme.negativeTextColor
        : Kirigami.Theme.highlightColor
    // The text stays while the block folds away.
    property var shownUpdate: block.update
    property real shown: block.update.banner || block.update.notes.length > 0 ? 1 : 0

    onUpdateChanged: {
        if (block.update.banner || block.update.notes.length > 0) {
            block.shownUpdate = block.update;
        }
    }

    implicitHeight: (content.implicitHeight + margin * 1.5) * shown
    opacity: shown
    clip: shown < 1
    visible: shown > 0

    Behavior on shown {
        enabled: block.animate

        NumberAnimation {
            duration: CardView.scaledMs(CardView.ROW_MS, Kirigami.Units.longDuration)
            easing.type: Easing.BezierSpline
            easing.bezierCurve: [0.4, 0, 0.2, 1, 1, 1]
        }
    }

    ColumnLayout {
        id: content

        x: block.margin
        y: block.margin * 1.5
        width: block.width - block.margin * 2
        spacing: block.margin

        Rectangle {
            Layout.fillWidth: true
            visible: block.shownUpdate.banner
            implicitHeight: bannerColumn.implicitHeight + Kirigami.Units.smallSpacing * 3
            radius: Kirigami.Units.smallSpacing * 1.5
            color: CardView.withAlpha(block.accent, 0.08)
            border.width: 1
            border.color: CardView.withAlpha(block.accent, 0.3)

            ColumnLayout {
                id: bannerColumn

                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                anchors.leftMargin: Kirigami.Units.largeSpacing
                anchors.rightMargin: Kirigami.Units.largeSpacing
                spacing: Kirigami.Units.smallSpacing

                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    text: block.shownUpdate.title
                    color: block.failed ? Kirigami.Theme.negativeTextColor
                        : Kirigami.Theme.textColor
                    font.weight: Font.DemiBold
                    wrapMode: Text.Wrap
                }

                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    visible: text !== ""
                    text: block.shownUpdate.detail
                    color: block.failed ? Kirigami.Theme.negativeTextColor
                        : Kirigami.Theme.textColor
                    font.pointSize: Kirigami.Theme.smallFont.pointSize
                    wrapMode: Text.Wrap
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing * 2

                    PlasmaComponents.Button {
                        visible: block.shownUpdate.updateText !== ""
                        enabled: block.shownUpdate.canUpdate
                        text: block.shownUpdate.updateText
                        onClicked: block.widget.pressUpdate()
                    }

                    PlasmaComponents.Button {
                        visible: block.shownUpdate.checkText !== ""
                        enabled: block.shownUpdate.canCheck
                        text: block.shownUpdate.checkText
                        onClicked: block.widget.pressCheckUpdate()
                    }
                }
            }
        }

        PlasmaComponents.Label {
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.smallSpacing
            visible: text !== ""
            text: block.shownUpdate.notes.join("\n")
            font: Kirigami.Theme.smallFont
            wrapMode: Text.Wrap
            opacity: 0.8
        }
    }
}
