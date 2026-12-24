using System.Diagnostics.CodeAnalysis;
using System.Globalization;
using System.Security;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;
using Allot.Tray.Core.Logging;
using Allot.Tray.Core.Notifications;
using Allot.Tray.Core.ServiceSettings;
using Allot.Tray.Core.Settings;
using Allot.Tray.Core.Startup;
using Allot.Tray.Core.TrayIcon;
using Allot.Tray.Core.ViewModels;
using Allot.Tray.Diagnostics;
using Allot.Tray.Flyout;
using Allot.Tray.Notifications;
using Allot.Tray.Settings;
using Allot.Tray.Startup;
using Allot.Tray.TrayIcon;

using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;

namespace Allot.Tray;

[SuppressMessage(
    "Design",
    "CA1001",
    Justification = "The app lives as long as the process; Quit disposes what it owns.")]
public sealed partial class App : Application
{
    private static readonly TimeSpan TickerFallback = TimeSpan.FromMilliseconds(1250);

    // How long Quit waits for Settings to save; allotd answers a write in milliseconds.
    private static readonly TimeSpan QuitSettleTimeout = TimeSpan.FromSeconds(2);

    private readonly CancellationTokenSource _stopping = new();
    private readonly FlyoutModel _model = new();
    private readonly StateClock _clock = new(TimeProvider.System);
    private readonly JobStops _stops = new(TimeProvider.System);
    private readonly JobAnswers _answers = new();
    private readonly ToastRules _toastRules = new(TimeProvider.System);
    private DispatcherQueue? _dispatcher;
    private DispatcherQueueTimer? _ticker;
    private DispatcherQueueTimer? _stopTimer;

    [SuppressMessage(
        "Performance",
        "CA1859",
        Justification = "Debug builds put the scenarios' fake daemon here.")]
    private IJobStopper? _stopper;
    private ServiceStatus _status = ServiceStatus.Starting;
    private UiState? _state;
#if DEBUG
    // A scenario or beside instance runs beside the real one, which owns the toast
    // registration.
    private readonly bool _toasts = !DebugScenario.RunsBeside;
#else
    private readonly bool _toasts = true;
#endif
    private DataDirectory? _data;
    private DaemonClient? _client;
    private DaemonPoller? _poller;
    private ServiceControl? _service;
    private UpdateActions? _updates;
    private SettingsHost? _settingsHost;
    private FlyoutWindow? _flyout;
    private FlyoutShell? _shell;
    private TrayController? _tray;
    private SettingsStore? _settingsStore;
    private TraySettings _settings = new();
    private Autostart? _autostart;
    private bool _launchAtLogon;
    private bool _notificationsOff;
    private bool _flyoutOpen;
    private bool _quitting;

    public App()
    {
        InitializeComponent();

        // A tray app has no window most of the time; it ends only on an explicit quit.
        DispatcherShutdownMode = DispatcherShutdownMode.OnExplicitShutdown;
    }

    /// <summary>
    /// Removes the tray icon and ends the app; the service keeps running.
    /// </summary>
    public void Quit()
    {
        if (!_quitting)
        {
            _quitting = true;
            _ = QuitAsync();
        }
    }

    private async Task QuitAsync()
    {
        AppLog.Write("quit");
        if (_settingsHost is { } host)
        {
            // An edit inside the save burst, or a save in flight, would be lost to the exit.
            await host.SettleAsync(QuitSettleTimeout).ConfigureAwait(true);
        }

        _stopping.Cancel();
        _tray?.Dispose();
        _client?.Dispose();
        if (_toasts)
        {
            Toasts.Unregister();
        }

        Exit();
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        _dispatcher = DispatcherQueue.GetForCurrentThread();
        _data = DataDirectory.FromEnvironment();
        AppLog.Initialize(TrayLog.In(_data.LogDirectory));
        UnhandledException += (_, e) => AppLog.Write($"unhandled: {e.Exception}");
        AppLog.Write($"started, data in {_data.Root}");
        AppInstance.GetCurrent().Activated += OnRedirectedActivation;
        Measure.Startup("launched");
        Measure.Start(_dispatcher, _model);

        if (_toasts)
        {
            Toasts.Register(_dispatcher, OnToastAction);
        }

        _settingsStore = new SettingsStore(SettingsFile(_data));
        _settings = _settingsStore.Load();
        _ = ReadNotificationsOff();
        _autostart = new Autostart(new RegistryAutostartStore(), Environment.ProcessPath ?? "");
        _ = ReadLaunchAtLogon();

        _client = DaemonClient.ForInstall(_data);
        _stopper = _client;
        _poller = new DaemonPoller(_client, new ServiceLauncher(_data), TimeProvider.System);
        _service = new ServiceControl(_poller, _data, _toastRules.ExpectStop);
        _updates = new UpdateActions(_client, _poller.PollNow, TimeProvider.System, AppLog.Write);
        _updates.Changed += () => _ = Show();
        _settingsHost = new SettingsHost(
            CreateSettingsServices,
            () => _settings.SettingsWindow,
            placement =>
            {
                _settings.SettingsWindow = placement;
                SaveSettings();
            });

        _flyout = new FlyoutWindow();
        _flyout.Diagnostic += message => AppLog.Write($"flyout: {message}");
        _flyout.OpenChanged += open => _poller.SetFlyoutOpen(open);
        _flyout.OpenChanged += open => _flyoutOpen = open;
        _flyout.OpenChanged += Measure.FlyoutOpen;
        _flyout.OpenChanged += Tick;
        _flyout.Opening += OnOpening;

        // Kill? goes back to Kill when focus leaves it, and so when the flyout does.
        _flyout.Activated += (_, args) =>
        {
            if (args.WindowActivationState == WindowActivationState.Deactivated
                && _stops.CancelConfirms())
            {
                _ = Show();
            }
        };
        var shell = new FlyoutShell(_flyout, _model, OpenLogs);
        _shell = shell;
        shell.ResourcesToggled += ToggleResources;
        shell.SettingsPressed += () => OpenSettings(null);
        shell.ServiceItemPressed += RunServiceItem;
        shell.KillPressed += OnKillPressed;
        shell.RemovePressed += OnRemovePressed;
        shell.AnswerPressed += OnAnswerPressed;
        shell.ConfirmCancelled += lease =>
        {
            if (_stops.Cancel(lease))
            {
                _ = Show();
            }
        };
        shell.StartServicePressed += StartService;
        shell.UpdatePressed += StartUpdate;
        shell.CheckUpdatePressed += () => _ = _updates?.CheckAsync(_stopping.Token);
        shell.LaunchAtLogonChanged += SetLaunchAtLogon;
        shell.FirstRunDonePressed += () => ChangeSettings(settings => settings.FirstRunDone = true);
        shell.NotificationSettingsPressed += () => _ = Toasts.OpenSettingsAsync();
        shell.MenuOpening += () =>
        {
            var item = ServiceMenu.ItemFor(_status);
            shell.ShowServiceItem(item.Text, item.Enabled);
            shell.ShowSettingsBlocked(SettingsBlocked());
        };
#if DEBUG
        if (_toasts)
        {
            shell.AddTestToasts(Core.Samples.Handoff.Toasts(), DisplayToast);
        }
#endif
        _flyout.SetContent(shell, shell);
        _flyout.Prewarm();

        // Times tick with each 1 s poll while the flyout is open; the ticker fills in only when a
        // poll is late, so a second never costs two updates.
        _ticker = _dispatcher.CreateTimer();
        _ticker.Interval = TickerFallback;
        _ticker.Tick += (_, _) => Show();

        // Countdowns and holds change cards on their own schedule, open or not.
        _stopTimer = _dispatcher.CreateTimer();
        _stopTimer.IsRepeating = false;
        _stopTimer.Tick += (_, _) => Show();

        _tray = new TrayController(
            _service,
            _data.LogDirectory,
            ToggleFlyout,
            OpenFlyout,
            Quit,
            ReadLaunchAtLogon,
            SetLaunchAtLogon,
            () => OpenSettings(null),
            SettingsBlocked);
        Measure.Startup("tray icon");
#if DEBUG
        if (DebugScenario.Name is { } scenario)
        {
            _stopper = new DebugScenario.Stopper(() => _scenario, _clock, EndScenarioJob);
            shell.AddScenarios(Core.Samples.Handoff.ScenarioNames, ShowScenario);
            ShowScenario(scenario);
            if (DebugScenario.SettingsPage is { } page)
            {
                OpenSettings(page);
            }

            return;
        }
#endif
        _poller.Updated += (_, result) => _dispatcher.TryEnqueue(() => Apply(result));
        _ = PollAsync(_poller);
        if (Measure.Cycle)
        {
            _ = MeasureCycle.RunAsync(_flyout, ToggleResources, Quit, _stopping.Token);
        }
        else if (Measure.Stress)
        {
            _ = MeasureCycle.StressAsync(_flyout, Quit, _stopping.Token);
        }
        else if (Measure.StartupOnly)
        {
            _ = MeasureCycle.StartupAsync(Quit, _stopping.Token);
        }
        else if (Measure.Soak)
        {
            _ = MeasureCycle.SoakAsync(_flyout, Quit, _stopping.Token);
        }

        // A toast clicked while the app was not running starts it with that activation.
        if (Toasts.ActionOf(AppInstance.GetCurrent().GetActivatedEventArgs()) is { } action)
        {
            OnToastAction(action);
        }
    }

    private async Task PollAsync(DaemonPoller poller)
    {
        try
        {
            await poller.RunAsync(_stopping.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            // Quit.
        }
    }

    private void Apply(PollResult result)
    {
#if DEBUG
        if (DebugScenario.Beside)
        {
            BesideShim.Fill(result.State);
        }
#endif
        Apply(result.Status, result.State, result.State ?? _poller?.LastKnown);
        ShowToasts(result);
    }

    // After the tray icon took the poll, so a toast's logo is the state it reports.
    private void ShowToasts(PollResult result)
    {
        if (!_toasts)
        {
            return;
        }

        // Asked of Windows only while there is a release to announce.
        var turnedOff = result.State?.Update?.Announce is not null && Toasts.AreTurnedOff();
        var update = _toastRules.Observe(
            result.Status,
            result.State,
            _poller?.LastKnown,
            _settings.Notifications,
            _flyoutOpen,
            turnedOff);
        foreach (var tag in update.Withdraw)
        {
            _ = Toasts.WithdrawAsync(tag);
        }

        foreach (var toast in update.Show)
        {
            DisplayToast(toast);
        }

        if (update.Announced is { } version)
        {
            _ = AnnounceAsync(version);
        }
    }

    // allotd keeps which release was announced, so no panel and no restart repeats the notice.
    private async Task AnnounceAsync(string version)
    {
        if (_client is null)
        {
            return;
        }

        try
        {
            var problem = await _client.UpdateAnnouncedAsync(version, _stopping.Token)
                .ConfigureAwait(true);
            if (problem is not null)
            {
                AppLog.Write($"announcing {version} failed: {problem}");
            }
        }
        catch (OperationCanceledException)
        {
            // Quit.
        }
    }

    private void StartUpdate()
    {
#if DEBUG
        if (Beside("update"))
        {
            return;
        }
#endif
        _ = _updates?.StartAsync(_stopping.Token);
    }

#if DEBUG
    // A beside instance leaves the installed tray app's service, autostart entry and install
    // alone; the log says what it skipped.
    private static bool Beside(string action)
    {
        if (DebugScenario.Beside)
        {
            AppLog.Write($"beside: {action} skipped");
        }

        return DebugScenario.Beside;
    }
#endif

    private void DisplayToast(ToastMessage toast)
    {
        if (_tray is not null)
        {
            var logo = Path.Combine(AppContext.BaseDirectory, "Assets", "Tray", _tray.LogoFileName);
            Toasts.Display(toast, logo);
        }
    }

    /// <param name="status">The service status of the poll.</param>
    /// <param name="live">The state allotd served, or <c>null</c> while it is not running.</param>
    /// <param name="shown">The state to show: the live one, or the last known one.</param>
    private void Apply(ServiceStatus status, UiState? live, UiState? shown)
    {
        _status = status;
        _state = shown;
        // Before anything shows the poll, so a press that it answers is already over.
        _updates?.Observe(live?.Update);
        _service?.Update(new PollResult(status, live));
        _clock.Received(live);
        if (live is null)
        {
            _ = _stops.CancelConfirms();
        }
        else
        {
            _stops.Observe(live);
            _answers.Observe(live);
        }

        var snapshot = Show();
        _tray?.Update(TrayStatus.From(snapshot));

        if (FirstRun.ShowsForTheFirstTime(snapshot, _settings))
        {
            AppLog.Write("first run: opening the flyout and turning on launch at logon");
            _settings.FirstRunShown = true;
            SaveSettings();
            SetLaunchAtLogon(true);
            OpenFlyout();
        }
    }

    private FlyoutSnapshot Show()
    {
        var measured = Measure.Updating();
        _ = _stops.Expire();
        var running = _status == ServiceStatus.Running && _state is not null;
        var state = running ? _stops.Merge(_state!) : _state;
        var stops = _stops.Views;
#if DEBUG
        if (_scenarioStops.Count > 0)
        {
            stops = _scenarioStops;
        }
#endif
        var firstRun = new FirstRunState(_settings.FirstRunDone, _launchAtLogon, _notificationsOff);
        var snapshot = FlyoutSnapshot.From(
            _status,
            state,
            stops,
            _clock.NowMs,
            firstRun,
            _answers.Views);

        // Closed, the snapshot only drives the tray icon and the first-run open, and values
        // catch up as the flyout opens, so a closed flyout's polls touch no binding. Rows that
        // come or go are applied at once, so their controls are built before the click.
        if (_flyoutOpen || _flyout?.IsOpening == true || _model.ChangesRows(snapshot))
        {
            _model.Apply(snapshot);
            _model.ApplyBanner(ServiceBanner.From(
                _status,
                _state,
                _poller?.StartProblem,
                TimeZoneInfo.Local,
                CultureInfo.CurrentCulture));
            _model.ApplyUpdate(UpdateView.From(
                _status,
                state?.Update,
                _updates?.Press ?? UpdatePress.None,
                TimeProvider.System.GetUtcNow(),
                TimeZoneInfo.Local,
                CultureInfo.CurrentCulture));
            _model.Resources.Apply(ResourcesView.From(
                _status,
                state,
                _settings.Meters,
                _settings.ResourcesExpanded));
            RestartTicker();
        }

        ScheduleStops();
        Measure.Updated(measured);
        return snapshot;
    }

    // A failed launch shows in the banner with the next poll, which the poller runs at once.
    private void StartService()
    {
#if DEBUG
        if (DebugScenario.Name is not null)
        {
            StartScenarioService();
            return;
        }

        if (Beside("start service"))
        {
            return;
        }
#endif
        _service?.Start();
    }

    /// <summary>
    /// Reads the autostart entry again, so a change made in Task Manager shows.
    /// </summary>
    private bool ReadLaunchAtLogon()
    {
        try
        {
            _launchAtLogon = _autostart?.IsOn ?? false;
        }
        catch (Exception error) when (IsRegistryError(error))
        {
            AppLog.Write($"reading launch at logon failed: {error.Message}");
        }

        return _launchAtLogon;
    }

    /// <summary>
    /// Reads again whether Windows has Allot's toasts turned off, so a change made in Windows
    /// Settings shows; the first-run card follows with the next <see cref="Show"/>.
    /// </summary>
    /// <returns>True when it changed.</returns>
    private bool ReadNotificationsOff()
    {
        var off = _toasts && Toasts.AreTurnedOff();
        if (off == _notificationsOff)
        {
            return false;
        }

        _notificationsOff = off;
        AppLog.Write($"toasts {(off ? "turned off" : "back on")} in Windows Settings");
        return true;
    }

    private void SetLaunchAtLogon(bool on)
    {
#if DEBUG
        if (Beside("launch at logon"))
        {
            return;
        }
#endif
        try
        {
            _autostart?.Set(on);
            AppLog.Write(
                $"launch at logon {(on ? "on" : "off")} in {RegistryAutostartStore.Location}");
        }
        catch (Exception error) when (IsRegistryError(error))
        {
            AppLog.Write($"turning launch at logon {(on ? "on" : "off")} failed: {error.Message}");
        }

        _ = ReadLaunchAtLogon();
        _ = Show();
    }

    private static bool IsRegistryError(Exception error) =>
        error is IOException or UnauthorizedAccessException or SecurityException;

    private void ToggleResources() => ChangeSettings(settings =>
        settings.ResourcesExpanded = !settings.ResourcesExpanded);

    private void ChangeSettings(Action<TraySettings> change)
    {
        change(_settings);
        SaveSettings();
        _ = Show();
    }

    // Settings are a convenience: a failed write is logged, and the flyout keeps the change for
    // this run.
    private void SaveSettings()
    {
        try
        {
            _settingsStore?.Save(_settings);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            AppLog.Write($"saving settings failed: {error.Message}");
        }
    }

    // A Debug scenario or beside instance keeps its own settings, so trying toggles there
    // leaves the real tray app's tray.json alone.
    private static string SettingsFile(DataDirectory data)
    {
#if DEBUG
        if (DebugScenario.RunsBeside)
        {
            return Path.Combine(data.Root, "tray-scenario.json");
        }
#endif
        return data.SettingsFile;
    }

    private void ScheduleStops()
    {
        if (_stopTimer is null)
        {
            return;
        }

        _stopTimer.Stop();
        if (_stops.NextChange is { } due)
        {
            // A few milliseconds late, so the second or hold has really passed.
            _stopTimer.Interval = due + TimeSpan.FromMilliseconds(15);
            _stopTimer.Start();
        }
    }

    private void OnKillPressed(long lease)
    {
#if DEBUG
        ClearScenarioStops();
#endif
        if (_answers.IsSending(lease))
        {
            return;
        }

        if (_stops.PressKill(lease) == StopPress.Send)
        {
            _toastRules.NoteLocalKill(lease);
            _ = StopAsync(lease, StopKind.Kill);
        }

        _ = Show();
    }

    private void OnRemovePressed(long lease)
    {
#if DEBUG
        ClearScenarioStops();
#endif
        if (_stops.PressRemove(lease))
        {
            _ = StopAsync(lease, StopKind.Remove);
        }

        _ = Show();
    }

    private void OnAnswerPressed(long lease, ResizeAnswer answer)
    {
        // Kill and an answer never run together on one card.
        if (!_stops.Views.ContainsKey(lease) && _answers.Press(lease, answer))
        {
            _ = AnswerAsync(lease, answer);
        }

        _ = Show();
    }

    // Runs on the UI thread: the continuation comes back to the dispatcher. An answer that goes
    // through leaves the card to the next poll, which carries the hold.
    private async Task AnswerAsync(long lease, ResizeAnswer answer)
    {
        if (_stopper is null)
        {
            return;
        }

        AnswerResult result;
        try
        {
            result = await _stopper.AnswerAsync(lease, answer, _stopping.Token)
                .ConfigureAwait(true);
        }
        catch (OperationCanceledException)
        {
            // Quit.
            return;
        }

        AppLog.Write(result.Answered
            ? $"answer {answer} of lease {lease}: taken"
            : $"answer {answer} of lease {lease} refused: {result.Text}");
        var announcement = _answers.Finished(lease, result);
        _ = Show();
        if (announcement is not null)
        {
            _model.Announce(announcement);
            _poller?.PollNow();
        }
    }

    // Runs on the UI thread: the continuation comes back to the dispatcher.
    private async Task StopAsync(long lease, StopKind kind)
    {
        if (_stopper is null)
        {
            return;
        }

        StopResult result;
        try
        {
            result = kind == StopKind.Kill
                ? await _stopper.KillAsync(lease, _stopping.Token).ConfigureAwait(true)
                : await _stopper.RemoveAsync(lease, _stopping.Token).ConfigureAwait(true);
        }
        catch (OperationCanceledException)
        {
            // Quit.
            return;
        }

        var verb = kind == StopKind.Kill ? "kill" : "remove";
        AppLog.Write(result.Ended
            ? $"{verb} of lease {lease}: ended{(result.Text.Length > 0 ? $", {result.Text}" : "")}"
            : $"{verb} of lease {lease} refused: {result.Text}");
        _stops.Finished(lease, result);
        _ = Show();
        _poller?.PollNow();
    }

    // Before the window measures its content, so it opens at the size it keeps.
    private void OnOpening()
    {
        _ = ReadNotificationsOff();
        _ = ReadLaunchAtLogon();
        _ = Show();
    }

    private void RestartTicker()
    {
        if (_flyoutOpen && _ticker is { } ticker)
        {
            ticker.Stop();
            ticker.Start();
        }
    }

    private void Tick(bool open)
    {
        if (open)
        {
            _ticker?.Start();
        }
        else
        {
            _ticker?.Stop();
            if (_stops.CancelConfirms())
            {
                _ = Show();
            }
        }
    }

#if DEBUG
    private string _scenario = "";
    private IReadOnlyDictionary<long, StopView> _scenarioStops = new Dictionary<long, StopView>();
    private DispatcherQueueTimer? _scenarioStart;

    private void ShowScenario(string name)
    {
        AppLog.Write($"showing scenario {name}");
        _scenario = name;
        _scenarioStops = Core.Samples.Handoff.Stops(name);

        // The first-run scenario starts from a fresh install every time it is picked.
        if (name == "first-run")
        {
            _settings.FirstRunDone = false;
            _settings.FirstRunShown = false;
            SaveSettings();
        }

        if (Core.Samples.Handoff.Preset(name) is { } preset)
        {
            _settings.ResourcesExpanded = preset.Expanded;
            _settings.Meters = preset.Meters ?? _settings.Meters;
            SaveSettings();
        }

        var (status, state) = Core.Samples.Handoff.Scenario(name);
        Apply(status, status == ServiceStatus.Running ? state : null, state);
    }

    // As in the prototype: Starting… for 1.4 s, then live data (the one scenario). The scenario
    // instance never launches the real allotd.
    private void StartScenarioService()
    {
        Apply(ServiceStatus.Starting, null, _state);
        _scenarioStart?.Stop();
        _scenarioStart = _dispatcher!.CreateTimer();
        _scenarioStart.Interval = TimeSpan.FromMilliseconds(1400);
        _scenarioStart.IsRepeating = false;
        _scenarioStart.Tick += (_, _) => ShowScenario("one");
        _scenarioStart.Start();
    }

    // A press in a scenario that starts in a Kill or Remove state hands the cards to the live
    // state machine.
    private void ClearScenarioStops() =>
        _scenarioStops = new Dictionary<long, StopView>();

    // The fake daemon ended a job: the scenario's state stops listing it, as allotd's would.
    private void EndScenarioJob(long lease)
    {
        if (_state is not { } state)
        {
            return;
        }

        var shown = state with
        {
            Active = state.Active.Where(job => job.Lease.Id != lease).ToList(),
            Queue = state.Queue.Where(job => job.Lease.Id != lease).ToList(),
        };
        Apply(_status, shown, shown);
    }
#endif

    // A second launch means the user wants to see the flyout, unless allot install or uninstall
    // asked the app to quit. The event arrives on a background thread.
    private void OnRedirectedActivation(object? sender, AppActivationArguments args)
    {
        var action = Toasts.ActionOf(args);
        var quit = args.Kind == ExtendedActivationKind.Launch
            && args.Data is Windows.ApplicationModel.Activation.ILaunchActivatedEventArgs launch
            && TrayCommand.AsksToQuit(launch.Arguments);
        _ = _dispatcher?.TryEnqueue(() =>
        {
            if (quit)
            {
                Quit();
            }
            else if (action is null)
            {
                OpenFlyout();
            }
            else
            {
                OnToastAction(action);
            }
        });
    }

    // Show and a click on the toast body both open the flyout at the toast's job.
    private void OnToastAction(ToastAction action)
    {
        switch (action.Action)
        {
            case Toasts.OpenLogs:
                OpenLogs();
                break;
            case Toasts.StartService:
                StartService();
                break;
            case Toasts.Update:
                StartUpdate();
                // The flyout shows "Updating", or why it did not start.
                OpenFlyout();
                break;
            default:
                OpenFlyout();
                _shell?.ScrollTo(action.Target);
                break;
        }
    }

    private void OpenLogs()
    {
        if (_data is not null)
        {
            LogFolder.Open(_data.LogDirectory);
        }
    }

    private void ToggleFlyout(TrayCallback click) =>
        _flyout?.Toggle(new Windows.Graphics.PointInt32(click.X, click.Y));

    private void RunServiceItem()
    {
#if DEBUG
        // A scenario instance starts its make-believe service, and stops nothing of the user's.
        if (DebugScenario.Name is not null)
        {
            if (ServiceMenu.ItemFor(_status).Action == ServiceAction.Start)
            {
                StartScenarioService();
            }
            else if (SettingsBlocked() is null)
            {
                _tray?.RunServiceItem();
            }

            return;
        }

        if (Beside("service item"))
        {
            return;
        }
#endif
        _tray?.RunServiceItem();
    }

    // Opens the Settings window, or says in the log why this instance may not.
    private void OpenSettings(string? pageId)
    {
        if (SettingsBlocked() is { } reason)
        {
            AppLog.Write($"settings: not opened, {reason}");
            return;
        }

        _settingsHost?.Open(pageId);
    }

    private SettingsServices CreateSettingsServices()
    {
        var data = _data!;
        var session = new SettingsSession(
            _client!,
            new TimeProviderSessionTimers(TimeProvider.System, SynchronizationContext.Current),
            Platform.Windows,
            cancellation => SettingsSession.ReadStopRecordAsync(data.StopFile, cancellation));
        var panel = new PanelHost(
            () => _settings,
            ChangeSettings,
            ReadLaunchAtLogon,
            SetLaunchAtLogon,
            () =>
            {
                _ = ReadNotificationsOff();
                return _notificationsOff;
            },
            () => _ = Toasts.OpenSettingsAsync());
        return new SettingsServices(session, _service!, _updates!, data, panel, OpenLogs);
    }

    /// <summary>
    /// Why this instance may not open Settings, or <c>null</c>: a Debug scenario instance runs
    /// beside the real tray app, so it opens Settings only under a test home, never against the
    /// user's own config.toml and allotd.
    /// </summary>
    private static string? SettingsBlocked()
    {
#if DEBUG
        if (DebugScenario.Beside)
        {
            return "Settings (in the installed tray app)";
        }

        return DebugScenario.Name is not null && DebugScenario.UsesRealHome()
            ? "Settings (needs a test USERPROFILE)"
            : null;
#else
        return null;
#endif
    }

    private void OpenFlyout() => _flyout?.Open();
}
