using System.Collections.Specialized;
using System.ComponentModel;
using System.Numerics;
using System.Runtime.InteropServices;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Links;
using Allot.Tray.Core.ViewModels;
using Allot.Tray.Links;

using Microsoft.UI.Composition;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;

using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.System;
using Windows.UI.Text;
using Windows.UI.ViewManagement;

namespace Allot.Tray.Flyout;

/// <summary>
/// The flyout's header and body. Rows of the <see cref="FlyoutModel"/> become controls that enter
/// and leave with a 240 ms height and opacity animation while the flyout is open; a row that
/// stays keeps its control, and its bindings update only the values that changed.
/// </summary>
public sealed partial class FlyoutShell : UserControl, IFlyoutContent
{
    private static readonly TimeSpan RowDuration = TimeSpan.FromMilliseconds(240);
    private static readonly TimeSpan PinRevealDuration = TimeSpan.FromMilliseconds(200);
    private static readonly TimeSpan PinFadeDuration = TimeSpan.FromMilliseconds(150);
    private const double PinWrapperWidth = 36;
    private const double RowGap = 6;

    // Meter and drive rows at 100% text (handoff section 5); the bar keeps at least this much
    // when large text widens the label and value columns.
    private const double MeterLabelWidth = 48;
    private const double MeterValueWidth = 108;
    private const double MinBarWidth = 48;

    // VirtualKey names no comma key; VK_OEM_COMMA.
    private const VirtualKey OemComma = (VirtualKey)188;

    private readonly FlyoutWindow _window;
    private readonly Action _openLogs;
    private readonly Dictionary<FlyoutRow, ContentControl> _hosts =
        new(ReferenceEqualityComparer.Instance);
    private readonly DataTemplateSelector _templates;

    // Rows still collapsing, and rows waiting at zero height for them to finish.
    private readonly Dictionary<ContentControl, Task> _leaving =
        new(ReferenceEqualityComparer.Instance);
    private readonly HashSet<ContentControl> _waiting = new(ReferenceEqualityComparer.Instance);
    private readonly UISettings _uiSettings = new();
    private readonly HashSet<Grid> _meterRows = [];
    private readonly Thickness _bodyPadding;
    private (double Width, double Left, double Right, double Reach) _bodyClip;
    private bool _pinShown;
    private double _reportedHeight;
    private string _updateTitle = "";

    // The Resources card's running expand or collapse, if any.
    private Storyboard? _resourcesStoryboard;

    // The card whose right-click menu is open: its items' clicks act on it.
    private JobCardRow? _menuRow;

    public FlyoutShell(FlyoutWindow window, FlyoutModel model, Action openLogs)
    {
        _window = window;
        _openLogs = openLogs;
        Model = model;
        InitializeComponent();
        _templates = (DataTemplateSelector)Resources["RowTemplates"];

        // Ctrl+, opens Settings from anywhere in the flyout, the menu closed or not.
        var settingsKey = new KeyboardAccelerator
        {
            Key = OemComma,
            Modifiers = VirtualKeyModifiers.Control,
        };
        settingsKey.Invoked += OnSettingsAccelerator;
        KeyboardAccelerators.Add(settingsKey);
        KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
        _bodyPadding = BodyPanel.Padding;

        foreach (var row in model.Rows)
        {
            RowsPanel.Children.Add(HostFor(row));
        }

        UpdateGaps();
        model.Rows.CollectionChanged += OnRowsChanged;
        _window.ModesChanged += SyncToggles;

        ResourcesRows.Visibility =
            model.Resources.Expanded ? Visibility.Visible : Visibility.Collapsed;
        model.Resources.PropertyChanged += (_, args) =>
        {
            if (args.PropertyName == nameof(ResourcesModel.Expanded))
            {
                ShowResourcesRows(Model.Resources.Expanded);
            }
        };

        // A collapsed card raises no SizeChanged, so its visibility reports the height too.
        _ = ResourcesCard.RegisterPropertyChangedCallback(
            VisibilityProperty,
            (_, _) => DispatcherQueue.TryEnqueue(() =>
            {
                UpdateBodyClip();
                ReportHeight();
            }));

        model.PropertyChanged += OnModelChanged;
        model.Announced += Announce;
        _uiSettings.TextScaleFactorChanged += (_, _) => DispatcherQueue.TryEnqueue(FitMeterRows);
    }

    public event Action? DesiredHeightChanged;

    /// <summary>
    /// A press of a card's Kill or Kill?, with its lease.
    /// </summary>
    public event Action<long>? KillPressed;

    /// <summary>
    /// A press of a card's Remove, with its lease.
    /// </summary>
    public event Action<long>? RemovePressed;

    /// <summary>
    /// A press of a card's More, Keep or Pin, with its lease and the answer.
    /// </summary>
    public event Action<long, ResizeAnswer>? AnswerPressed;

    /// <summary>
    /// Esc on a card's Kill?, or focus leaving it, with its lease.
    /// </summary>
    public event Action<long>? ConfirmCancelled;

    /// <summary>
    /// A press of the Resources card's chevron.
    /// </summary>
    public event Action? ResourcesToggled;

    /// <summary>
    /// A press of ⋯ › Settings, or Ctrl+, in the flyout.
    /// </summary>
    public event Action? SettingsPressed;

    /// <summary>
    /// A press of ⋯ › Stop service or Start service.
    /// </summary>
    public event Action? ServiceItemPressed;

    /// <summary>
    /// A press of the service-down banner's Start service.
    /// </summary>
    public event Action? StartServicePressed;

    /// <summary>
    /// A press of the update banner's Update or Try again.
    /// </summary>
    public event Action? UpdatePressed;

    /// <summary>
    /// A press of the update banner's Check now.
    /// </summary>
    public event Action? CheckUpdatePressed;

    /// <summary>
    /// The first-run card's Launch at logon switch was flipped, with its new state.
    /// </summary>
    public event Action<bool>? LaunchAtLogonChanged;

    /// <summary>
    /// A press of the first-run card's Done.
    /// </summary>
    public event Action? FirstRunDonePressed;

    /// <summary>
    /// The ⋯ menu is about to open; its items can still change.
    /// </summary>
    public event Action? MenuOpening;

    /// <summary>
    /// A press of Open notification settings on the first-run card.
    /// </summary>
    public event Action? NotificationSettingsPressed;

    public FlyoutModel Model { get; }

    public double DesiredHeight =>
        Header.ActualHeight + BodyPanel.ActualHeight + BodyScroller.Margin.Bottom
            + ResourcesHeight;

    // The docked card with its margin, or nothing while it is hidden.
    private double ResourcesHeight =>
        ResourcesCard.Visibility == Visibility.Visible
            ? ResourcesCard.ActualHeight + ResourcesCard.Margin.Top + ResourcesCard.Margin.Bottom
            : 0;

    public static string ResourcesToggleName(bool expanded) =>
        expanded ? "Collapse resources" : "Expand resources";

    /// <summary>
    /// A meter row's accessible name, for example <c>CPU 64%</c>.
    /// </summary>
    public static string Spoken(string label, string value) => $"{label} {value}";

    /// <summary>
    /// A drive bar's fill as a star column; <see cref="RestShare"/> is the track after it.
    /// </summary>
    public static GridLength Share(double fraction) =>
        new(Math.Clamp(fraction, 0, 1), GridUnitType.Star);

    public static GridLength RestShare(double fraction) =>
        new(1 - Math.Clamp(fraction, 0, 1), GridUnitType.Star);

    public static Visibility Shows(HeaderGlyph glyph, string name) =>
        glyph.ToString() == name ? Visibility.Visible : Visibility.Collapsed;

    public static Visibility ShowsMark(HeaderGlyph glyph) =>
        glyph == HeaderGlyph.Error ? Visibility.Collapsed : Visibility.Visible;

    /// <summary>
    /// The idle mark is dimmed, like the idle tray icon.
    /// </summary>
    public static double MarkOpacity(HeaderGlyph glyph) => glyph == HeaderGlyph.Idle ? 0.5 : 1;

    /// <summary>
    /// For <see cref="ActionMorph.IsShownProperty"/>: the action buttons move instead of switching
    /// their visibility.
    /// </summary>
    public static bool Is(CardAction action, string name) => action.ToString() == name;

    /// <summary>
    /// The spacer keeps the action's place while a stop is under way, not once the card ended.
    /// </summary>
    public static bool KeepsSpace(CardAction action, bool isEnded) =>
        action == CardAction.None && !isEnded;

    public static Visibility ShowsIcon(DetailIcon icon, string name) =>
        icon.ToString() == name ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>
    /// A detail line with a leading icon, a benchmark's status, wraps instead of truncating.
    /// </summary>
    public static TextWrapping Wraps(DetailIcon icon) =>
        icon == DetailIcon.None ? TextWrapping.NoWrap : TextWrapping.WrapWholeWords;

    public static Visibility Hides(bool hidden) =>
        hidden ? Visibility.Collapsed : Visibility.Visible;

    /// <summary>
    /// A tooltip for non-empty text; an empty string would still show an empty tooltip.
    /// </summary>
    public static object? Tip(string text) => string.IsNullOrEmpty(text) ? null : text;

    /// <summary>
    /// A line that only shows when it has text, such as a Recently finished row's statistics.
    /// </summary>
    public static Visibility ShowsText(string text) => Hides(string.IsNullOrEmpty(text));

    /// <summary>
    /// The hairline above every Recently finished row but the first.
    /// </summary>
    public static Thickness TopLine(bool first) => new(0, first ? 0 : 1, 0, 0);

    /// <summary>
    /// Last known rows show at 55% while the service is down (handoff section 6).
    /// </summary>
    public static double Dimmed(bool isLastKnown) => isLastKnown ? 0.55 : 1;

    public static Visibility ShowsBanner(ServiceBanner banner) =>
        Hides(banner == ServiceBanner.Hidden);

    public static string BannerText(ServiceBanner banner) => banner.Text;

    public static string BannerProblem(ServiceBanner banner) => banner.Problem;

    public static Visibility ShowsProblem(ServiceBanner banner) =>
        Hides(banner.Problem.Length == 0);

    public static Visibility ShowsStart(ServiceBanner banner) =>
        Hides(banner.Button == BannerButton.None);

    /// <summary>
    /// Starting… is the same button, muted and disabled.
    /// </summary>
    public static bool CanStart(ServiceBanner banner) => banner.Button == BannerButton.Start;

    public static string StartText(ServiceBanner banner) =>
        banner.Button == BannerButton.Starting ? "Starting…" : "Start service";

    public static string Caption(ServiceBanner banner) => banner.Caption;

    public static Visibility ShowsCaption(ServiceBanner banner) =>
        Hides(banner.Caption.Length == 0);

    public static string OnOff(bool on) => on ? "On" : "Off";

    public static Visibility ShowsIf(bool shown) => Hides(!shown);

    /// <summary>
    /// Ended cards (Stopped, Removed, Finished, Ended by allotd) show tile, command and chip at 50%.
    /// </summary>
    public static double Ended(bool isEnded) => isEnded ? 0.5 : 1;

    /// <summary>
    /// Stopped and Removed commands are struck through; a finished one is not.
    /// </summary>
    public static TextDecorations StruckThrough(bool isStruck) =>
        isStruck ? TextDecorations.Strikethrough : TextDecorations.None;

    public void FocusFirst()
    {
        Control first = _pinShown ? PinButton : StayOpenButton;
        _ = first.Focus(FocusState.Programmatic);
    }

    /// <summary>
    /// Sets ⋯ › Stop service or Start service for the service's status; the app calls it as the
    /// menu opens.
    /// </summary>
    public void ShowServiceItem(string text, bool enabled)
    {
        ServiceItem.Text = text;
        ServiceItem.IsEnabled = enabled;
    }

    /// <summary>
    /// Disables ⋯ › Settings with the reason, or enables it for <c>null</c>.
    /// </summary>
    public void ShowSettingsBlocked(string? reason)
    {
        SettingsItem.Text = reason ?? "Settings";
        SettingsItem.IsEnabled = reason is null;
    }

#if DEBUG
    /// <summary>
    /// Lists the handoff scenarios under More options while a Debug build shows one.
    /// </summary>
    public void AddScenarios(IReadOnlyList<string> names, Action<string> show)
    {
        var scenarios = new MenuFlyoutSubItem { Text = "Scenario" };
        foreach (var name in names)
        {
            var item = new MenuFlyoutItem { Text = name };
            item.Click += (_, _) => show(name);
            scenarios.Items.Add(item);
        }

        MoreMenu.Items.Insert(0, scenarios);
    }

    /// <summary>
    /// Lists one of each toast under More options, to check their look and buttons without the
    /// events that fire them.
    /// </summary>
    public void AddTestToasts(
        IReadOnlyList<Core.Notifications.ToastMessage> toasts,
        Action<Core.Notifications.ToastMessage> show)
    {
        var tests = new MenuFlyoutSubItem { Text = "Test toasts" };
        foreach (var toast in toasts)
        {
            var item = new MenuFlyoutItem { Text = toast.Title };
            item.Click += (_, _) => show(toast);
            tests.Items.Add(item);
        }

        MoreMenu.Items.Insert(0, tests);
    }
#endif

    /// <summary>
    /// Scrolls the body so the row with this key is at its top (the toast's Show), or to the
    /// top when no such row shows.
    /// </summary>
    /// <param name="key">A <see cref="FlyoutRow.Key"/>, or <c>null</c>.</param>
    public void ScrollTo(string? key) =>
        // Low priority: a row the latest poll added gets its layout first.
        _ = DispatcherQueue.TryEnqueue(
            Microsoft.UI.Dispatching.DispatcherQueuePriority.Low,
            () =>
            {
                var host = _hosts.FirstOrDefault(pair => pair.Key.Key == key).Value;
                var offset = host is null
                    ? 0
                    : host.TransformToVisual(BodyPanel).TransformPoint(default).Y
                        - BodyPanel.Padding.Top;
                _ = BodyScroller.ChangeView(null, Math.Max(0, offset), null, true);
            });

    private static KeySpline Spline(double x1, double y1, double x2, double y2) =>
        new() { ControlPoint1 = new Point(x1, y1), ControlPoint2 = new Point(x2, y2) };

    private static DoubleAnimationUsingKeyFrames SplineTo(
        DependencyObject target,
        string property,
        double value,
        TimeSpan duration,
        KeySpline spline)
    {
        var animation = new DoubleAnimationUsingKeyFrames { EnableDependentAnimation = true };
        animation.KeyFrames.Add(new SplineDoubleKeyFrame
        {
            KeyTime = KeyTime.FromTimeSpan(duration),
            Value = value,
            KeySpline = spline,
        });
        Storyboard.SetTarget(animation, target);
        Storyboard.SetTargetProperty(animation, property);
        return animation;
    }

    private static DoubleAnimation FadeTo(DependencyObject target, double value, TimeSpan duration)
    {
        var animation = new DoubleAnimation { To = value, Duration = duration };
        Storyboard.SetTarget(animation, target);
        Storyboard.SetTargetProperty(animation, nameof(Opacity));
        return animation;
    }

    // The handoff's standard curve for card height and opacity, cubic-bezier(.4,0,.2,1).
    private static KeySpline RowCurve() => Spline(0.4, 0, 0.2, 1);

    private bool Animate => _window.Behavior.IsOpen && !_window.IsOpening && IsLoaded;

    /// <summary>
    /// Expands or collapses the Resources card's rows over 240 ms, height and opacity together
    /// as cards enter and leave; with reduced motion they only fade. The summary, which the model
    /// fills as soon as the card collapses, fades in while the rows slide away. A toggle during
    /// the animation turns around from where it is.
    /// </summary>
    private void ShowResourcesRows(bool expanded)
    {
        var height = ResourcesRows.ActualHeight;
        var opacity = ResourcesRows.Opacity;
        _resourcesStoryboard?.Stop();
        _resourcesStoryboard = null;
        ResourcesRows.ClearValue(HeightProperty);
        ResourcesSummary.Opacity = 1;

        if (!Animate || ResourcesCard.Visibility != Visibility.Visible)
        {
            ResourcesRows.Opacity = 1;
            ResourcesRows.Visibility = expanded ? Visibility.Visible : Visibility.Collapsed;
            return;
        }

        var wasShown = ResourcesRows.Visibility == Visibility.Visible;
        ResourcesRows.Visibility = Visibility.Visible;
        ResourcesRows.Opacity = wasShown ? opacity : 0;
        var storyboard = new Storyboard();
        storyboard.Children.Add(FadeTo(ResourcesRows, expanded ? 1 : 0, RowDuration));
        if (_window.AnimationsEnabled)
        {
            var target = 0.0;
            if (expanded)
            {
                ResourcesRows.Measure(new Size(
                    ResourcesCard.ActualWidth - ResourcesCard.BorderThickness.Left
                        - ResourcesCard.BorderThickness.Right,
                    double.PositiveInfinity));
                target = ResourcesRows.DesiredSize.Height;
            }

            ResourcesRows.Height = wasShown ? height : 0;
            storyboard.Children.Add(
                SplineTo(ResourcesRows, nameof(Height), target, RowDuration, RowCurve()));
        }

        if (!expanded)
        {
            ResourcesSummary.Opacity = 0;
            storyboard.Children.Add(FadeTo(ResourcesSummary, 1, RowDuration));
        }

        storyboard.Completed += (_, _) =>
        {
            if (_resourcesStoryboard != storyboard)
            {
                return;
            }

            storyboard.Stop();
            _resourcesStoryboard = null;
            ResourcesRows.ClearValue(HeightProperty);
            ResourcesRows.Opacity = 1;
            ResourcesRows.Visibility = expanded ? Visibility.Visible : Visibility.Collapsed;
            ResourcesSummary.Opacity = 1;
        };
        _resourcesStoryboard = storyboard;
        // Qualified: inside a control, Measure alone is UIElement.Measure.
        Diagnostics.Measure.Animation(
            expanded ? "resources-expand" : "resources-collapse", RowDuration);
        storyboard.Begin();
    }

    private void OnStayOpenClick(object sender, RoutedEventArgs e) =>
        _window.SetStayOpen(StayOpenButton.IsChecked == true);

    private void OnPinClick(object sender, RoutedEventArgs e) =>
        _window.SetPinned(PinButton.IsChecked == true);

    private void OnMenuOpening(object? sender, object e) => MenuOpening?.Invoke();

    private void OnMenuOpened(object? sender, object e)
    {
        MorePressed.Opacity = 1;
        MoreButton.IsExpanded = true;
        _window.SetMenuOpen(true);
    }

    private void OnMenuClosed(object? sender, object e)
    {
        MorePressed.Opacity = 0;
        MoreButton.IsExpanded = false;
        _window.SetMenuOpen(false);
    }

    // The summary and the update banner's title are polite live regions (handoff, Keyboard),
    // but Narrator reads a change only when the element raises one; the binding updates the text
    // first.
    private void OnModelChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName == nameof(FlyoutModel.Summary))
        {
            RaiseLiveRegionChanged(SummaryText);
        }
        else if (args.PropertyName == nameof(FlyoutModel.UpdateBanner)
            && Model.UpdateBanner.Title != _updateTitle)
        {
            _updateTitle = Model.UpdateBanner.Title;
            RaiseLiveRegionChanged(UpdateTitle);
        }
    }

    private void RaiseLiveRegionChanged(TextBlock text) =>
        _ = DispatcherQueue.TryEnqueue(() =>
        {
            if (_window.Behavior.IsOpen)
            {
                FrameworkElementAutomationPeer.CreatePeerForElement(text)
                    ?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
            }
        });

    // A stop's outcome appears after focus has moved on from its card, so it is spoken as a
    // notification instead.
    private void Announce(string text)
    {
        if (_window.Behavior.IsOpen)
        {
            FrameworkElementAutomationPeer.CreatePeerForElement(SummaryText)?.RaiseNotificationEvent(
                AutomationNotificationKind.ActionCompleted,
                AutomationNotificationProcessing.ImportantAll,
                text,
                "stop");
        }
    }

    private void OnMeterRowLoaded(object sender, RoutedEventArgs e)
    {
        var row = (Grid)sender;
        _ = _meterRows.Add(row);
        FitColumns(row);
    }

    private void OnMeterRowUnloaded(object sender, RoutedEventArgs e) =>
        _ = _meterRows.Remove((Grid)sender);

    private void OnMeterRowSizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (e.NewSize.Width != e.PreviousSize.Width)
        {
            FitColumns((Grid)sender);
        }
    }

    private void FitMeterRows()
    {
        foreach (var row in _meterRows)
        {
            FitColumns(row);
        }
    }

    /// <summary>
    /// With Windows Text size above 100% the label and value columns widen with their text, by
    /// the same amount in every row so the bars stay aligned; the bar keeps what is left, but at
    /// least <see cref="MinBarWidth"/>, and the value truncates past that.
    /// </summary>
    private void FitColumns(Grid row)
    {
        var scale = _uiSettings.TextScaleFactor;
        var label = Math.Ceiling(MeterLabelWidth * scale);
        var value = Math.Ceiling(MeterValueWidth * scale);
        var room = row.ActualWidth - row.Padding.Left - row.Padding.Right
            - (2 * row.ColumnSpacing) - MinBarWidth;
        if (room > 0 && label + value > room)
        {
            value = Math.Max(MeterValueWidth, room - label);
        }

        row.ColumnDefinitions[0].Width = new GridLength(label);
        row.ColumnDefinitions[2].Width = new GridLength(value);
    }

    private void OnOpenLogsClick(object sender, RoutedEventArgs e) => _openLogs();

    private void OnNotificationSettingsClick(object sender, object e) =>
        NotificationSettingsPressed?.Invoke();

    private void OnSettingsClick(object sender, RoutedEventArgs e) => SettingsPressed?.Invoke();

    private void OnSettingsAccelerator(
        KeyboardAccelerator sender,
        KeyboardAcceleratorInvokedEventArgs args)
    {
        if (SettingsItem.IsEnabled)
        {
            args.Handled = true;
            SettingsPressed?.Invoke();
        }
    }

    private void OnServiceItemClick(object sender, RoutedEventArgs e) =>
        ServiceItemPressed?.Invoke();

    private void OnResourcesToggleClick(object sender, RoutedEventArgs e) =>
        ResourcesToggled?.Invoke();

    // A tap on the chevron is its Click's; anywhere else in the header toggles the card too.
    private void OnResourcesHeaderTapped(object sender, TappedRoutedEventArgs e)
    {
        for (var element = e.OriginalSource as DependencyObject;
            element is not null;
            element = VisualTreeHelper.GetParent(element))
        {
            if (element == ResourcesToggle)
            {
                return;
            }
        }

        ResourcesToggled?.Invoke();
    }

    private static JobCardRow? RowOf(object sender) =>
        (sender as FrameworkElement)?.DataContext as JobCardRow;

    // Kill and Kill? share one cell of the card's top line.
    private static Button? Sibling(DependencyObject button, string name) =>
        (VisualTreeHelper.GetParent(button) as Panel)?.Children.OfType<Button>()
            .FirstOrDefault(sibling => sibling.Name == name);

    /// <summary>
    /// Kill turns into Kill? and focus moves to it; a press of Kill? that goes through moves
    /// focus on to the next control, as the button is gone.
    /// </summary>
    private void OnKillClick(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is not { } row)
        {
            return;
        }

        var button = (Button)sender;
        var confirming = row.Action == CardAction.Confirm;
        var next = confirming
            ? FocusManager.FindNextElement(
                FocusNavigationDirection.Next,
                new FindNextElementOptions { SearchRoot = XamlRoot.Content }) as Control
            : null;
        KillPressed?.Invoke(row.LeaseId);

        if (!confirming && row.Action == CardAction.Confirm
            && Sibling(button, "ConfirmButton") is { } confirm)
        {
            _ = DispatcherQueue.TryEnqueue(() => confirm.Focus(FocusState.Programmatic));
        }
        else if (confirming && row.Action != CardAction.Confirm)
        {
            _ = DispatcherQueue.TryEnqueue(() =>
            {
                if (next?.Focus(FocusState.Programmatic) != true)
                {
                    FocusFirst();
                }
            });
        }
    }

    private void OnStartServiceClick(object sender, RoutedEventArgs e) =>
        StartServicePressed?.Invoke();

    private void OnUpdateClick(object sender, RoutedEventArgs e) => UpdatePressed?.Invoke();

    private void OnCheckUpdateClick(object sender, RoutedEventArgs e) =>
        CheckUpdatePressed?.Invoke();

    // Toggled also fires when the binding sets the switch from the model; only a flip by the
    // user differs from the row.
    private void OnLaunchAtLogonToggled(object sender, RoutedEventArgs e)
    {
        if (sender is not ToggleSwitch { DataContext: WelcomeRow row } toggle
            || toggle.IsOn == row.LaunchAtLogon)
        {
            return;
        }

        LaunchAtLogonChanged?.Invoke(toggle.IsOn);

        // A failed write leaves the entry as it was, and the switch shows that.
        if (toggle.IsOn != row.LaunchAtLogon)
        {
            toggle.IsOn = row.LaunchAtLogon;
        }
    }

    // The card leaves with Done, so focus goes back to the header.
    private void OnFirstRunDoneClick(object sender, RoutedEventArgs e)
    {
        FirstRunDonePressed?.Invoke();
        _ = DispatcherQueue.TryEnqueue(FocusFirst);
    }

    // The strip leaves with the press, so focus goes back to the header.
    private void OnAnswerClick(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { } row && sender is Button { Tag: string tag })
        {
            AnswerPressed?.Invoke(
                row.LeaseId,
                tag switch
                {
                    "more" => ResizeAnswer.More,
                    "keep" => ResizeAnswer.Keep,
                    _ => ResizeAnswer.Pin,
                });
            _ = DispatcherQueue.TryEnqueue(FocusFirst);
        }
    }

    private void OnRemoveClick(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { } row)
        {
            RemovePressed?.Invoke(row.LeaseId);
        }
    }

    private void OnCommandLinkClick(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { } row)
        {
            ShowApp(row);
        }
    }

    private void OnProjectLinkClick(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { } row)
        {
            OpenFolder(row);
        }
    }

    // The tooltip and Narrator name the app as soon as the command is hovered or focused.
    private void OnCommandLinkPointerEntered(object sender, PointerRoutedEventArgs e) =>
        LookUpAppName(RowOf(sender));

    private void OnCommandLinkFocused(object sender, RoutedEventArgs e) =>
        LookUpAppName(RowOf(sender));

    private void OnCardMenuOpening(object? sender, object e)
    {
        _menuRow = (sender as MenuFlyout)?.Target?.DataContext as JobCardRow;
        LookUpAppName(_menuRow);
    }

    private void OnCardMenuOpened(object? sender, object e) => _window.SetMenuOpen(true);

    private void OnCardMenuClosed(object? sender, object e) => _window.SetMenuOpen(false);

    private void OnShowAppItemClick(object sender, RoutedEventArgs e)
    {
        if (_menuRow is { CommandIsLink: true } row)
        {
            ShowApp(row);
        }
    }

    private void OnOpenFolderItemClick(object sender, RoutedEventArgs e)
    {
        if (_menuRow is { FolderIsLink: true } row)
        {
            OpenFolder(row);
        }
    }

    private void OnCopyCommandItemClick(object sender, RoutedEventArgs e)
    {
        if (_menuRow is { } row)
        {
            Copy(row.Command);
        }
    }

    private void OnCopyFolderItemClick(object sender, RoutedEventArgs e)
    {
        if (_menuRow is { FolderIsLink: true } row)
        {
            Copy(row.ProjectPath);
        }
    }

    private static void LookUpAppName(JobCardRow? row)
    {
        if (row is { CommandIsLink: true, AppName: null })
        {
            row.SetAppName(HostApps.NameOf(row.HostChain, row.ProjectPath));
        }
    }

    /// <summary>
    /// Brings the job's host app forward, in this click handler: only the process that got the
    /// click may take the foreground. The flyout closes once the app is in front.
    /// </summary>
    private void ShowApp(JobCardRow row)
    {
        var (outcome, name) = HostApps.Bring(row.HostChain, row.ProjectPath);
        row.SetAppName(name);
        if (outcome == BringOutcome.Shown)
        {
            _window.LinkActed(true);
            return;
        }

        Fail(row, LinkText.Note(outcome, row.AppName), outcome == BringOutcome.Gone);
    }

    private void OpenFolder(JobCardRow row)
    {
        var outcome = ProjectFolder.Open(row.ProjectPath);
        if (outcome == FolderOutcome.Opened)
        {
            _window.LinkActed(true);
            return;
        }

        Fail(row, LinkText.Note(outcome, row.Project), appGone: false);
    }

    // The flyout stays open so the note shows; Narrator hears it once.
    private void Fail(JobCardRow row, string note, bool appGone)
    {
        var token = row.ShowNote(note, appGone);
        Model.Announce(note);
        _window.LinkActed(false);
        _ = ClearNoteLaterAsync(row, token);
    }

    private static async Task ClearNoteLaterAsync(JobCardRow row, int token)
    {
        await Task.Delay(LinkText.NoteDuration).ConfigureAwait(true);
        row.ClearNote(token);
    }

    // Another app holding the clipboard open makes this throw; the copy is then lost.
    private static void Copy(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        try
        {
            Clipboard.SetContent(package);
        }
        catch (COMException error)
        {
            AppLog.Write($"copying to the clipboard failed: {error.Message}");
        }
    }

    // Esc cancels the confirm and stays in the flyout; the window's own Esc handler skips a
    // handled key.
    private void OnConfirmKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Escape && RowOf(sender) is { } row)
        {
            e.Handled = true;
            ConfirmCancelled?.Invoke(row.LeaseId);
        }
    }

    private void OnConfirmLostFocus(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { Action: CardAction.Confirm } row)
        {
            ConfirmCancelled?.Invoke(row.LeaseId);
        }
    }

    private void OnConfirmLoaded(object sender, RoutedEventArgs e)
    {
        var confirm = (Button)sender;
        confirm.Loaded -= OnConfirmLoaded;
        _ = confirm.RegisterPropertyChangedCallback(VisibilityProperty, OnConfirmVisibilityChanged);
    }

    /// <summary>
    /// When Kill? goes back to Kill (the countdown ran out, or Esc) while it has focus, focus
    /// goes back to Kill instead of being lost.
    /// </summary>
    private void OnConfirmVisibilityChanged(DependencyObject sender, DependencyProperty property)
    {
        var confirm = (Button)sender;
        if (confirm.Visibility != Visibility.Collapsed || confirm.FocusState == FocusState.Unfocused)
        {
            return;
        }

        _ = DispatcherQueue.TryEnqueue(() =>
        {
            if (Sibling(confirm, "KillButton") is { Visibility: Visibility.Visible } kill)
            {
                _ = kill.Focus(FocusState.Programmatic);
            }
        });
    }

    private void OnHeaderSizeChanged(object sender, SizeChangedEventArgs e)
    {
        ReportDragRegion();
        ReportHeight();
    }

    private void OnBodySizeChanged(object sender, SizeChangedEventArgs e) => ReportHeight();

    private void OnResourcesSizeChanged(object sender, SizeChangedEventArgs e)
    {
        UpdateBodyClip();
        ReportHeight();
    }

    private void OnBodyScrollerSizeChanged(object sender, SizeChangedEventArgs e) =>
        UpdateBodyClip();

    /// <summary>
    /// The Resources card's rounded top corners leave a notch on each side; scrolled rows show in
    /// them instead of ending in a straight cut along the card's top. The body
    /// reaches one corner radius under the card, its bottom padding grows by as much so the last
    /// row still stops above the card, and a clip hides what lies under the card itself.
    /// </summary>
    private void UpdateBodyClip()
    {
        var docked = ResourcesCard.Visibility == Visibility.Visible;
        var reach = docked ? ResourcesCard.CornerRadius.TopLeft : 0;
        if (BodyScroller.Margin.Bottom != -reach)
        {
            BodyScroller.Margin = new Thickness(0, 0, 0, -reach);
            BodyPanel.Padding = _bodyPadding with { Bottom = _bodyPadding.Bottom + reach };
        }

        var visual = ElementCompositionPreview.GetElementVisual(BodyScroller);
        var width = BodyScroller.ActualWidth;
        var top = BodyScroller.ActualHeight - reach;
        if (!docked || width <= 0 || top <= 0)
        {
            visual.Clip = null;
            _bodyClip = default;
            return;
        }

        var left = ResourcesCard.TransformToVisual(BodyScroller).TransformPoint(default).X;
        var right = left + ResourcesCard.ActualWidth;

        // The shape is drawn once against the card's top edge, reaching far above it; a height
        // change, every frame of a row's enter or leave, only moves it.
        var shape = (width, left, right, reach);
        if (shape != _bodyClip || visual.Clip is not CompositionGeometricClip clip)
        {
            _bodyClip = shape;
            clip = visual.Compositor.CreateGeometricClip(
                visual.Compositor.CreatePathGeometry(CompositionPaths.Create(
                    NotchedTop(width, left, right, reach))));
            visual.Clip = clip;
        }

        clip.Offset = new Vector2(0, (float)top);
    }

    // Everything above y = 0, plus the two notches beside the card's rounded top corners, which
    // reach down to y = reach. Each corner is a quarter circle, drawn as a cubic Bézier.
    private static PathFigure NotchedTop(double width, double left, double right, double reach)
    {
        const double far = 100_000;
        var k = reach * 0.5523;
        return new PathFigure(new Point(0, -far))
            .LineTo(width, -far)
            .LineTo(width, 0)
            .LineTo(right, 0)
            .LineTo(right, reach)
            .CurveTo(
                new Point(right, reach - k),
                new Point(right - reach + k, 0),
                new Point(right - reach, 0))
            .LineTo(left + reach, 0)
            .CurveTo(
                new Point(left + reach - k, 0),
                new Point(left, reach - k),
                new Point(left, reach))
            .LineTo(left, 0)
            .LineTo(0, 0);
    }

    // Pin slides out of a wrapper that clips it, so the summary truncates as the space shrinks.
    private void OnPinWrapperSizeChanged(object sender, SizeChangedEventArgs e) =>
        PinWrapper.Clip = new RectangleGeometry
        {
            Rect = new Rect(0, 0, e.NewSize.Width, e.NewSize.Height),
        };

    private void ReportHeight()
    {
        var height = DesiredHeight;
        if (height != _reportedHeight)
        {
            _reportedHeight = height;
            DesiredHeightChanged?.Invoke();
        }
    }

    /// <summary>
    /// The header from its left edge up to the first button: glyph and summary, no controls.
    /// </summary>
    private void ReportDragRegion()
    {
        FrameworkElement firstButton = _pinShown ? PinWrapper : StayOpenButton;
        var header = Header.TransformToVisual(this).TransformPoint(default);
        var buttonLeft = firstButton.TransformToVisual(this).TransformPoint(default).X;
        _window.SetDragRegion(
            new Rect(header.X, header.Y, buttonLeft - header.X, Header.ActualHeight));
    }

    private void SyncToggles()
    {
        var behavior = _window.Behavior;
        StayOpenButton.IsChecked = behavior.StayOpen;
        LockOpenIcon.Visibility = behavior.StayOpen ? Visibility.Collapsed : Visibility.Visible;
        LockClosedIcon.Visibility = behavior.StayOpen ? Visibility.Visible : Visibility.Collapsed;
        PinButton.IsChecked = behavior.Pinned;
        PinIcon.Visibility = behavior.Pinned ? Visibility.Collapsed : Visibility.Visible;
        PinnedIcon.Visibility = behavior.Pinned ? Visibility.Visible : Visibility.Collapsed;
        ShowPin(behavior.StayOpen);
        ReportDragRegion();
    }

    /// <summary>
    /// Reveals or hides Pin: the wrapper's width animates 0 to 36 over 200 ms while Pin fades in
    /// over 150 ms. While hidden Pin is out of the tab order and hidden from assistive tech.
    /// </summary>
    private void ShowPin(bool show)
    {
        if (show == _pinShown)
        {
            return;
        }

        _pinShown = show;
        PinButton.IsTabStop = show;
        PinButton.IsHitTestVisible = show;
        AutomationProperties.SetAccessibilityView(
            PinButton, show ? AccessibilityView.Content : AccessibilityView.Raw);

        var width = show ? PinWrapperWidth : 0;
        var opacity = show ? 1 : 0;
        if (!_window.AnimationsEnabled || !Animate)
        {
            PinWrapper.Width = width;
            PinButton.Opacity = opacity;
            return;
        }

        var storyboard = new Storyboard();
        storyboard.Children.Add(SplineTo(
            PinWrapper, nameof(Width), width, PinRevealDuration, Spline(0.1, 0.9, 0.2, 1)));
        storyboard.Children.Add(FadeTo(PinButton, opacity, PinFadeDuration));
        Diagnostics.Measure.Animation("pin-reveal", PinRevealDuration);
        storyboard.Completed += (_, _) =>
        {
            // Keep the final values as local values, so the next reveal starts from them.
            storyboard.Stop();
            PinWrapper.Width = width;
            PinButton.Opacity = opacity;
            ReportDragRegion();
        };
        storyboard.Begin();
    }

    private ContentControl HostFor(FlyoutRow row)
    {
        var host = new ContentControl
        {
            Content = row,
            ContentTemplateSelector = _templates,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            IsTabStop = false,
        };
        _hosts[row] = host;
        return host;
    }

    private void OnRowsChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        var entering = new List<ContentControl>();
        switch (e.Action)
        {
            case NotifyCollectionChangedAction.Add:
                for (var i = 0; i < e.NewItems!.Count; i++)
                {
                    var row = (FlyoutRow)e.NewItems[i]!;
                    var host = HostFor(row);
                    RowsPanel.Children.Insert(PanelIndexAfter(e.NewStartingIndex + i), host);
                    entering.Add(host);
                }

                break;
            case NotifyCollectionChangedAction.Remove:
                foreach (FlyoutRow row in e.OldItems!)
                {
                    Leave(row);
                }

                break;
            case NotifyCollectionChangedAction.Move:
                var moved = _hosts[(FlyoutRow)e.NewItems![0]!];
                _ = RowsPanel.Children.Remove(moved);
                RowsPanel.Children.Insert(PanelIndexAfter(e.NewStartingIndex), moved);
                break;
            case NotifyCollectionChangedAction.Replace:
            case NotifyCollectionChangedAction.Reset:
                // FlyoutModel.Sync never replaces or resets; rebuild if that ever changes.
                RowsPanel.Children.Clear();
                _hosts.Clear();
                foreach (var row in Model.Rows)
                {
                    RowsPanel.Children.Add(HostFor(row));
                }

                break;
        }

        // Gaps first: an entering row measures its target height with its gap.
        UpdateGaps();
        foreach (var host in entering)
        {
            _ = EnterAfterLeavingAsync(host);
        }
    }

    /// <summary>
    /// A row that arrives while others are still collapsing waits for them at zero height, so a
    /// swap (the last job card giving way to Recently finished) shrinks and then grows instead of
    /// doing both at once; with reduced motion the height then changes once.
    /// </summary>
    private async Task EnterAfterLeavingAsync(ContentControl host)
    {
        if (!Animate || _leaving.Count == 0)
        {
            Enter(host);
            return;
        }

        var leaving = _leaving.Values.ToList();
        _ = _waiting.Add(host);
        host.Opacity = 0;
        host.Height = 0;
        await Task.WhenAll(leaving).ConfigureAwait(true);

        // A row that left again while it waited is already gone.
        if (_waiting.Remove(host))
        {
            host.ClearValue(HeightProperty);
            host.Opacity = 1;
            Enter(host);
        }
    }

    /// <summary>
    /// Where the row at <paramref name="index"/> goes in the panel: before the control of the next
    /// row that has one. Leaving controls stay where they were until they collapse.
    /// </summary>
    private int PanelIndexAfter(int index)
    {
        for (var i = index + 1; i < Model.Rows.Count; i++)
        {
            if (_hosts.TryGetValue(Model.Rows[i], out var next)
                && RowsPanel.Children.IndexOf(next) is >= 0 and var position)
            {
                return position;
            }
        }

        return RowsPanel.Children.Count;
    }

    // The body has a 6 px gap between rows; it is the top padding of every row but the first,
    // so it collapses with the row.
    private void UpdateGaps()
    {
        for (var i = 0; i < RowsPanel.Children.Count; i++)
        {
            ((ContentControl)RowsPanel.Children[i]).Padding =
                new Thickness(0, i == 0 ? 0 : RowGap, 0, 0);
        }
    }

    private void Enter(ContentControl host)
    {
        if (!Animate)
        {
            return;
        }

        host.Opacity = 0;
        var storyboard = new Storyboard();
        storyboard.Children.Add(FadeTo(host, 1, RowDuration));
        Diagnostics.Measure.Animation("card-enter", RowDuration);
        if (_window.AnimationsEnabled)
        {
            host.Measure(new Size(RowsPanel.ActualWidth - RowsPanel.Padding.Left
                - RowsPanel.Padding.Right, double.PositiveInfinity));
            var height = host.DesiredSize.Height;
            host.Height = 0;
            storyboard.Children.Add(SplineTo(host, nameof(Height), height, RowDuration, RowCurve()));
        }

        storyboard.Completed += (_, _) =>
        {
            storyboard.Stop();
            host.ClearValue(HeightProperty);
            host.Opacity = 1;
        };
        storyboard.Begin();
    }

    private void Leave(FlyoutRow row)
    {
        var host = _hosts[row];
        _ = _hosts.Remove(row);
        if (!Animate || _waiting.Remove(host))
        {
            _ = RowsPanel.Children.Remove(host);
            return;
        }

        var left = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        _leaving[host] = left.Task;
        host.IsHitTestVisible = false;
        var storyboard = new Storyboard();
        storyboard.Children.Add(FadeTo(host, 0, RowDuration));
        Diagnostics.Measure.Animation("card-leave", RowDuration);
        if (_window.AnimationsEnabled)
        {
            host.Height = host.ActualHeight;
            storyboard.Children.Add(SplineTo(host, nameof(Height), 0, RowDuration, RowCurve()));
        }

        storyboard.Completed += (_, _) =>
        {
            _ = RowsPanel.Children.Remove(host);
            _ = _leaving.Remove(host);
            UpdateGaps();
            left.SetResult();
        };
        storyboard.Begin();
    }
}
