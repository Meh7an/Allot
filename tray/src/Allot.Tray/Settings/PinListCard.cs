using Allot.Tray.Core.ServiceSettings;

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;

namespace Allot.Tray.Settings;

/// <summary>
/// The pinned jobs inside the Resize group: the setting's title and help, then one row per pin
/// with its command, its project, a cores number and Remove. Every change writes the whole list.
/// A pin is added by answering a resize, so there is no Add.
/// </summary>
internal sealed class PinListCard
{
    private readonly PageContext _context;
    private readonly PinListModel _model;
    private readonly StackPanel _list = new() { Spacing = 4 };
    private readonly TextBlock _empty = SettingsUi.Text(PinListModel.Empty, "BodyTextBlockStyle");
    private readonly TextBlock _refused = SettingsUi.Text(string.Empty, "SettingsErrorTextStyle");
    private IReadOnlyList<PinRow>? _shown;
    private bool? _shownEditable;

    public PinListCard(PageContext context, PinListModel model)
    {
        _context = context;
        _model = model;
        var help = new TextBlock { Style = SettingsUi.Style("SettingsHelpTextStyle") };
        help.Inlines.Add(new Run { Text = model.Spec.Help });
        help.Inlines.Add(new Run { Text = "  " });
        help.Inlines.Add(new Run
        {
            Text = model.Key,
            FontFamily = SettingsUi.Mono,
            FontSize = 11,
        });
        AutomationProperties.SetName(_list, model.Label);
        AutomationProperties.SetHelpText(_list, $"{model.Spec.Help} {model.Key}");
        Root = new StackPanel
        {
            Spacing = 8,
            Children =
            {
                SettingsUi.Text(model.Label, "BodyTextBlockStyle"),
                help,
                _list,
                _empty,
                _refused,
            },
        };
        _refused.Visibility = Visibility.Collapsed;
        model.PropertyChanged += (_, _) => Sync();
        context.Session.PropertyChanged += (_, _) => Sync();
        Sync();
    }

    /// <summary>
    /// The card's content, for the Resize group's card.
    /// </summary>
    public UIElement Root { get; }

    private bool Editable => !_context.Session.ReadOnly;

    // The rows are built again only when the model made new ones or the read-only state changed,
    // so focus stays in a cores box through refreshes.
    private void Sync()
    {
        var rows = _model.Rows;
        var editable = Editable;
        if (!ReferenceEquals(rows, _shown) || editable != _shownEditable)
        {
            _shown = rows;
            _shownEditable = editable;
            Rebuild(rows, editable);
        }

        _empty.Visibility = SettingsUi.Shows(rows.Count == 0);
        _list.Visibility = SettingsUi.Shows(rows.Count > 0);

        // allotd's reason for a refused write; a bad number shows on its own row.
        var refusal = _model.Issue is { Kind: IssueKind.Service } issue
            ? SettingsUi.NoteFor(issue, _context.Number)
            : null;
        _refused.Text = refusal?.Text ?? string.Empty;
        _refused.Visibility = SettingsUi.Shows(refusal is not null);
    }

    private void Rebuild(IReadOnlyList<PinRow> rows, bool editable)
    {
        _list.Children.Clear();
        foreach (var row in rows)
        {
            _list.Children.Add(Row(row, editable));
        }
    }

    private Grid Row(PinRow pin, bool editable)
    {
        var command = new TextBlock
        {
            Text = pin.Command,
            FontFamily = SettingsUi.Mono,
            TextTrimming = TextTrimming.CharacterEllipsis,
        };
        var text = new StackPanel { Children = { command } };
        if (pin.Project.Length > 0)
        {
            text.Children.Add(SettingsUi.Text(pin.Project, "SettingsHelpTextStyle"));
        }

        var editor = new NumberEditor(pin.Cores);
        AutomationProperties.SetName(editor.Field, $"Cores for {pin.Command}");
        var remove = SettingsUi.Button("Remove", () => _model.Remove(pin.Index));
        AutomationProperties.SetName(remove, pin.RemoveName);
        remove.IsEnabled = editable;
        var note = SettingsUi.Text(string.Empty, "SettingsErrorTextStyle");
        note.Visibility = Visibility.Collapsed;
        pin.Cores.PropertyChanged += (_, _) =>
        {
            editor.Sync(!_context.Session.ReadOnly);
            var issue = SettingsUi.NoteFor(pin.Cores.Issue, _context.Number);
            note.Text = issue?.Text ?? string.Empty;
            note.Visibility = SettingsUi.Shows(issue is not null);
        };
        editor.Sync(editable);

        var grid = new Grid { ColumnSpacing = 12, Padding = new Thickness(0, 4, 0, 4) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = SettingsUi.Star });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        UIElement[] cells = [text, editor.Root, remove];
        for (var column = 0; column < cells.Length; column++)
        {
            var cell = (FrameworkElement)cells[column];
            cell.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(cell, column);
            grid.Children.Add(cell);
        }

        Grid.SetRow(note, 1);
        Grid.SetColumnSpan(note, 3);
        grid.Children.Add(note);
        ToolTipService.SetToolTip(grid, pin.Job);
        return grid;
    }
}
