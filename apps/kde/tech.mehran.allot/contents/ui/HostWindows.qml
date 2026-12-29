import QtQuick
import org.kde.taskmanager as TaskManager

// Every window of the session, for a job card's command to bring its app forward. Plasma may change
// this module between versions, so main.qml loads it on its own: without it only the links fail.
TaskManager.TasksModel {
    id: tasks

    function list() {
        const windows = [];
        for (let row = 0; row < tasks.count; row += 1) {
            const index = tasks.makeModelIndex(row);
            const read = (role) => tasks.data(index, role);
            if (read(TaskManager.AbstractTasksModel.IsWindow) !== true) {
                continue;
            }
            const activated = read(TaskManager.AbstractTasksModel.LastActivated);
            windows.push({
                row: row,
                pid: read(TaskManager.AbstractTasksModel.AppPid),
                title: read(Qt.DisplayRole) ?? "",
                app: read(TaskManager.AbstractTasksModel.AppName) ?? "",
                lastActivated: activated instanceof Date ? activated.getTime() : 0,
                stacking: read(TaskManager.AbstractTasksModel.StackingOrder) ?? 0,
            });
        }
        return windows;
    }

    function activate(row) {
        tasks.requestActivate(tasks.makeModelIndex(row));
    }

    groupMode: TaskManager.TasksModel.GroupDisabled
    filterByVirtualDesktop: false
    filterByScreen: false
    filterByActivity: false
    filterNotMinimized: false
}
