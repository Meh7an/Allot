using Allot.Tray.Core.ServiceSettings;

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;

namespace Allot.Tray.Settings;

/// <summary>
/// The pinned jobs inside the Resize group: the setting's title and help, then one row per pin
/// with its command, its project, its cores above its RAM, and Remove. Every change writes the
/// whole list. A pin is added by answering a resize, so there is no Add.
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
    // so focus stays in a number box through refreshes.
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

        var editors = new StackPanel { Spacing = 4 };
        editors.Children.Add(Editor(pin.Cores, pin.Command, editable));
        if (pin.Ram is { } ram)
        {
            editors.Children.Add(Editor(ram, pin.Command, editable));
        }

        var remove = SettingsUi.Button("Remove", () => _model.Remove(pin.Index));
        AutomationProperties.SetName(remove, pin.RemoveName);
        remove.IsEnabled = editable;

        var grid = new Grid { ColumnSpacing = 12, Padding = new Thickness(0, 4, 0, 4) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = SettingsUi.Star });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        UIElement[] cells = [text, editors, remove];
        for (var column = 0; column < cells.Length; column++)
        {
            var cell = (FrameworkElement)cells[column];
            cell.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(cell, column);
            grid.Children.Add(cell);
        }

        ToolTipService.SetToolTip(grid, pin.Job);
        return grid;
    }

    // A number of the pin with what is wrong with it below, or that an empty RAM box pins the
    // cores only.
    private StackPanel Editor(NumberModel model, string command, bool editable)
    {
        var editor = new NumberEditor(model);
        AutomationProperties.SetName(editor.Field, $"{model.Label} for {command}");
        AutomationProperties.SetHelpText(editor.Field, model.Spec.Help);
        var error = SettingsUi.Text(string.Empty, "SettingsErrorTextStyle");
        var empty = SettingsUi.Text(PinListModel.CoresOnly, "SettingsHelpTextStyle");
        model.PropertyChanged += (_, _) => Show(!_context.Session.ReadOnly);
        Show(editable);
        return new StackPanel { Children = { editor.Root, error, empty } };

        void Show(bool enabled)
        {
            editor.Sync(enabled);
            var issue = SettingsUi.NoteFor(model.Issue, _context.Number);
            error.Text = issue?.Text ?? string.Empty;
            error.Visibility = SettingsUi.Shows(issue is not null);
            empty.Visibility = SettingsUi.Shows(model is PinRamModel { Value: null, Issue: null });
        }
    }
}
