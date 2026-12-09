import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

import "../code/settings-view.mjs" as View

// The pinned jobs: one row per pin with its command, project, a cores number and Remove. A pin
// is added by answering a resize, so there is no Add. Every change writes the whole list. The
// rows are read from the model again on every revision, so a refresh keeps the focus in a field
// while the pins' jobs and cores stay.
SettingsSection {
    id: list

    property var host: null
    property var section: null
    readonly property var pins: list.section.pins
    readonly property int rowCount: {
        list.host.revision;
        return list.pins.rows.length;
    }
    readonly property var refusal: {
        list.host.revision;
        return View.pinRefusal(list.pins, list.host.number);
    }

    Layout.leftMargin: 0
    Layout.rightMargin: 0
    title: list.section.title
    help: list.pins.spec.help
    enabled: !list.host.readOnly

    Repeater {
        model: list.rowCount

        ColumnLayout {
            id: row

            required property int index
            readonly property var pin: {
                list.host.revision;
                return list.pins.rows[row.index];
            }
            readonly property var view: {
                list.host.revision;
                // A removed pin's row is dropped just after the rows shrink.
                return row.pin === undefined ? null
                    : View.pinRowView(row.pin, list.host.number, list.host.readOnly);
            }

            Layout.fillWidth: true
            spacing: 0

            RowLayout {
                Layout.fillWidth: true

                ColumnLayout {
                    // The full job reads as the row's tooltip.
                    Layout.fillWidth: true
                    spacing: 0

                    QQC2.Label {
                        Layout.fillWidth: true
                        text: row.pin?.command ?? ""
                        elide: Text.ElideRight
                        font.family: "monospace"
                    }

                    QQC2.Label {
                        Layout.fillWidth: true
                        text: row.pin?.project ?? ""
                        visible: text !== ""
                        elide: Text.ElideRight
                        font: Kirigami.Theme.smallFont
                    }

                    HoverHandler {
                        id: hover
                    }

                    QQC2.ToolTip.text: row.pin?.job ?? ""
                    QQC2.ToolTip.visible: hover.hovered
                    QQC2.ToolTip.delay: 500
                }

                NumberEditor {
                    host: list.host
                    setting: row.pin?.cores ?? null
                    view: row.view
                }

                QQC2.Button {
                    text: "Remove"
                    Accessible.name: row.pin?.removeName ?? ""
                    onClicked: {
                        list.pins.remove(row.index);
                        list.host.changed();
                    }
                }
            }

            RowNotes {
                view: row.view
            }
        }
    }

    QQC2.Label {
        Layout.fillWidth: true
        text: View.NO_PINS_TEXT
        visible: list.rowCount === 0
        wrapMode: Text.Wrap
    }

    RowNotes {
        view: list.refusal
    }
}
