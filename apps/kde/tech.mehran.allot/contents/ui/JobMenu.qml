import QtQuick
import org.kde.plasma.extras as PlasmaExtras

import "../code/card-view.mjs" as CardView

// A job card's context menu: its two links, then the copies. What a card cannot do is greyed out in
// place, so the order never changes.
PlasmaExtras.Menu {
    id: menu

    required property var job
    required property var widget

    property string showText: ""
    property var keyboardItem: null

    signal copyRequested(string text)

    function prepare(item) {
        menu.showText = CardView.menuShowText(menu.widget.appName(menu.job.id));
        menu.visualParent = item;
    }

    function openAt(item, x, y) {
        menu.prepare(item);
        menu.open(x, y);
    }

    // From the keyboard.
    function openBelow(item) {
        menu.prepare(item);
        menu.openRelative();
        menu.keyboardItem = item;
    }

    // The control gets the focus back once the menu has closed, but not as the keyboard's, so it
    // would show no ring.
    readonly property Connections focusReturn: Connections {
        target: menu.keyboardItem

        function onActiveFocusChanged() {
            if (menu.keyboardItem.activeFocus) {
                menu.keyboardItem.focusReason = Qt.TabFocusReason;
                menu.keyboardItem = null;
            }
        }
    }

    placement: PlasmaExtras.Menu.BottomPosedLeftAlignedPopup

    PlasmaExtras.MenuItem {
        text: menu.showText
        icon: CardView.SHOW_ICON
        enabled: menu.job.links.command
        onClicked: menu.widget.pressShow(menu.job.id)
    }

    PlasmaExtras.MenuItem {
        text: CardView.MENU_OPEN_FOLDER
        icon: CardView.FOLDER_ICON
        enabled: menu.job.links.folder
        onClicked: menu.widget.pressOpenFolder(menu.job.id)
    }

    PlasmaExtras.MenuItem {
        separator: true
    }

    PlasmaExtras.MenuItem {
        text: CardView.MENU_COPY_COMMAND
        icon: CardView.COPY_ICON
        onClicked: menu.copyRequested(menu.job.command)
    }

    PlasmaExtras.MenuItem {
        text: CardView.MENU_COPY_FOLDER_PATH
        icon: CardView.COPY_ICON
        enabled: menu.job.links.folder
        onClicked: menu.copyRequested(menu.job.session.projectPath)
    }
}
