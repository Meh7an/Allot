using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.ServiceSettings;
using Allot.Tray.Core.Tests.Support;

namespace Allot.Tray.Core.Tests;

/// <summary>
/// The pinned jobs list of the Admission page's Resize group: its rows, the whole-list
/// <c>set_pins</c> saves, the cores number's issues, and a settings state from a newer allotd
/// with kinds this window does not know.
/// </summary>
[TestClass]
public sealed class PinListTests
{
    private const string Job = "cargo test --workspace|e:\\work\\app";

    [TestMethod]
    public async Task TheFixturesPinLoadsWithItsCommandAndProject()
    {
        var harness = await LoadAsync();

        var pins = As<PinListModel>(harness.Session.Setting("resize.pins"));

        var row = pins.Rows.Single();
        Assert.AreEqual(Job, row.Job);
        Assert.AreEqual("cargo test --workspace", row.Command);
        Assert.AreEqual("app", row.Project);
        Assert.AreEqual(6, row.Cores.Value);
        Assert.AreEqual("Unpin cargo test --workspace", row.RemoveName);
        Assert.AreEqual("Pinned jobs", pins.Label);
        Assert.IsFalse(pins.CanReset);
    }

    [TestMethod]
    public async Task APinListSitsLastInTheResizeGroup()
    {
        var harness = await LoadAsync();

        var group = harness.Session.Pages.SelectMany(page => page.Groups)
            .Single(candidate => candidate.Spec.Id == "resize");

        Assert.AreEqual("resize.pins", group.Settings[^1].Key);
    }

    [TestMethod]
    public void AJobWithoutAFolderHasNoProject()
    {
        var row = Model(Pin("make", 4)).Rows.Single();

        Assert.AreEqual("make", row.Command);
        Assert.AreEqual("", row.Project);
    }

    [TestMethod]
    public async Task EditingCoresSavesTheWholeList()
    {
        var harness = await LoadAsync();
        var pins = As<PinListModel>(harness.Session.Setting("resize.pins"));

        pins.Rows[0].Cores.Commit(8);
        Assert.AreEqual(8, pins.Value[0].Cores);
        harness.Fire();

        var change = (Change.SetPins)harness.Client.Patches[^1].Changes.Single();
        var pin = change.Pins.Single();
        Assert.AreEqual(Job, pin.Job);
        Assert.AreEqual(8f, pin.Cores);
    }

    [TestMethod]
    public void EditingCoresKeepsThePinsRam()
    {
        var pins = Model(Pin("cargo test", 6) with { RamMb = 6144 });

        pins.Rows[0].Cores.Commit(4);

        var pin = pins.Value.Single();
        Assert.AreEqual(4f, pin.Cores);
        Assert.AreEqual(6144UL, pin.RamMb);
    }

    [TestMethod]
    public void APinsRamShowsInItsBestUnit()
    {
        var rows = Model(
            Pin("a", 2) with { RamMb = 6144 },
            Pin("b", 2) with { RamMb = 1500 },
            Pin("c", 2)).Rows;

        Assert.AreEqual((6.0, "GB"), (rows[0].Ram!.Shown, rows[0].Ram!.Unit.Name));
        Assert.AreEqual((1500.0, "MB"), (rows[1].Ram!.Shown, rows[1].Ram!.Unit.Name));
        Assert.AreEqual((null, "GB"), (rows[2].Ram!.Shown, rows[2].Ram!.Unit.Name));
    }

    [TestMethod]
    public void EditingRamSavesTheWholeListAndKeepsTheCores()
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2) with { RamMb = 1024 }, Pin("b", 4));

        pins.Rows[1].Ram!.Commit(4);

        var change = (Change.SetPins)host.Changes.Single();
        CollectionAssert.AreEqual(
            new[] { Pin("a", 2) with { RamMb = 1024 }, Pin("b", 4) with { RamMb = 4096 } },
            change.Pins.ToArray());
    }

    [TestMethod]
    public void AnEmptiedRamBoxPinsTheCoresOnly()
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2) with { RamMb = 4096 });

        pins.Rows[0].Ram!.Commit(double.NaN);

        Assert.IsNull(pins.Rows[0].Ram!.Issue);
        Assert.AreEqual(Pin("a", 2), ((Change.SetPins)host.Changes.Single()).Pins.Single());
    }

    [TestMethod]
    [DataRow(0.0)]
    [DataRow(-1.0)]
    public void ABadRamValueShowsTheIssueAndSendsNothing(double ram)
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2) with { RamMb = 4096 });

        pins.Rows[0].Ram!.Commit(ram);

        Assert.AreEqual(IssueKind.Range, pins.Rows[0].Ram!.Issue?.Kind);
        Assert.IsNull(pins.Rows[0].Cores.Issue);
        Assert.IsNotNull(pins.Issue);
        Assert.IsEmpty(host.Changes);
        Assert.AreEqual(4096UL, pins.Value[0].RamMb);
    }

    [TestMethod]
    public void EmptyingABadRamValueOfACoresOnlyPinSendsNothing()
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2));
        pins.Rows[0].Ram!.Commit(0);

        pins.Rows[0].Ram!.Commit(double.NaN);

        Assert.IsNull(pins.Issue);
        Assert.IsEmpty(host.Changes);
    }

    [TestMethod]
    public void RamChangedElsewhereBuildsTheRowsAgain()
    {
        var pins = Model(Pin("a", 2) with { RamMb = 4096 });
        var rows = pins.Rows;

        _ = pins.Take(new SettingValue.PinsValue
        {
            Key = "resize.pins",
            Value = [Pin("a", 2) with { RamMb = 2048 }],
        });

        Assert.AreNotSame(rows, pins.Rows);
        Assert.AreEqual(2.0, pins.Rows[0].Ram!.Shown);
    }

    [TestMethod]
    public void AnOlderAllotdWithoutARamFieldShowsNoRamAndKeepsIt()
    {
        var spec = PinSpec();
        var control = (SettingControl.PinList)spec.Control;
        spec = spec with
        {
            Control = control with
            {
                Fields = [.. control.Fields.Where(field => field.Key != "ram_mb")],
            },
        };
        var pins = new PinListModel(
            spec, new RecordingHost(), [Pin("a", 2) with { RamMb = 4096 }]);

        Assert.IsNull(pins.Rows[0].Ram);
        pins.Rows[0].Cores.Commit(4);
        Assert.AreEqual(Pin("a", 4) with { RamMb = 4096 }, pins.Value.Single());
    }

    [TestMethod]
    public async Task RemovingSavesTheListWithoutThePin()
    {
        var harness = await LoadAsync();
        var pins = As<PinListModel>(harness.Session.Setting("resize.pins"));

        pins.Remove(0);
        Assert.IsEmpty(pins.Rows);
        harness.Fire();

        var change = (Change.SetPins)harness.Client.Patches[^1].Changes.Single();
        Assert.IsEmpty(change.Pins);
    }

    [TestMethod]
    public void EditingOnePinKeepsTheOthers()
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2), Pin("b", 4), Pin("c", 8));

        pins.Rows[1].Cores.Commit(5);

        var change = (Change.SetPins)host.Changes.Single();
        CollectionAssert.AreEqual(
            new[] { ("a|", 2f), ("b|", 5f), ("c|", 8f) },
            change.Pins.Select(pin => (pin.Job, pin.Cores)).ToArray());
    }

    [TestMethod]
    [DataRow(0.0)]
    [DataRow(-1.0)]
    [DataRow(double.NaN)]
    public void ABadCoresValueShowsTheIssueAndSendsNothing(double cores)
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2));

        pins.Rows[0].Cores.Commit(cores);

        Assert.IsNotNull(pins.Rows[0].Cores.Issue);
        Assert.IsNotNull(pins.Issue);
        Assert.IsEmpty(host.Changes);
        Assert.AreEqual(2, pins.Value[0].Cores);
    }

    [TestMethod]
    public void ZeroCoresIsTheRangeIssueOfAnyCoresNumber()
    {
        var pins = Model(Pin("a", 2));

        pins.Rows[0].Cores.Commit(0);

        var issue = pins.Rows[0].Cores.Issue;
        Assert.IsNotNull(issue);
        Assert.AreEqual(IssueKind.Range, issue.Kind);
        Assert.IsNotEmpty(ValueText.IssueText(issue, number => number.ToString(CultureInfo.InvariantCulture)));
    }

    [TestMethod]
    public void AGoodValueAfterABadOneClearsTheIssueAndSends()
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2));
        pins.Rows[0].Cores.Commit(0);

        pins.Rows[0].Cores.Commit(3);

        Assert.IsNull(pins.Rows[0].Cores.Issue);
        Assert.IsNull(pins.Issue);
        Assert.AreEqual(3f, ((Change.SetPins)host.Changes.Single()).Pins[0].Cores);
    }

    [TestMethod]
    public void BackAtTheSavedNumberAfterABadOneSendsNothing()
    {
        var host = new RecordingHost();
        var pins = Model(host, Pin("a", 2));
        pins.Rows[0].Cores.Commit(0);

        pins.Rows[0].Cores.Commit(2);

        Assert.IsNull(pins.Issue);
        Assert.IsEmpty(host.Changes);
    }

    [TestMethod]
    public void ARefreshKeepsTheRowsWhileTheJobsAndCoresMatch()
    {
        var pins = Model(Pin("a", 2), Pin("b", 4));
        var rows = pins.Rows;

        _ = pins.Take(new SettingValue.PinsValue
        {
            Key = "resize.pins",
            Value = [Pin("a", 2), Pin("b", 4)],
        });

        Assert.AreSame(rows, pins.Rows);
    }

    [TestMethod]
    public void AHandEditedFileBuildsTheRowsAgain()
    {
        var pins = Model(Pin("a", 2), Pin("b", 4));
        var rows = pins.Rows;

        _ = pins.Take(new SettingValue.PinsValue
        {
            Key = "resize.pins",
            Value = [Pin("a", 2), Pin("b", 5)],
        });

        Assert.AreNotSame(rows, pins.Rows);
        Assert.AreEqual(5, pins.Rows[1].Cores.Value);
    }

    [TestMethod]
    public void ARefusedPinNamesItsPositionAndField()
    {
        var pins = Model(Pin("a", 2), Pin("b", 4));

        Assert.AreEqual(
            "Pin 2: Cores must be above 0",
            pins.DescribeProblem("resize.pins[1].cores", "must be above 0"));
        Assert.AreEqual(
            "Pin 1: RAM must be above 0",
            pins.DescribeProblem("resize.pins[0].ram_mb", "must be above 0"));
        Assert.AreEqual(
            "Pinned jobs must be valid",
            pins.DescribeProblem("resize.pins", "must be valid"));
    }

    [TestMethod]
    public async Task ASpecWithUnknownKindsStillLoadsEverythingElse()
    {
        var state = WithUnknownKinds();
        Assert.AreEqual(typeof(SettingControl), FutureSpec(state).Control.GetType());
        Assert.AreEqual(typeof(SettingValue), state.Values[^1].GetType());

        var harness = await LoadAsync(state);
        var plain = await LoadAsync();

        Assert.IsNull(harness.Session.Setting("future.gauge"));
        Assert.IsNull(harness.Session.Setting("future.pins_like"));
        Assert.IsNotNull(harness.Session.Setting("admission.headroom_pct"));
        Assert.IsNotNull(harness.Session.Setting("classifier.rules"));
        Assert.IsNotNull(harness.Session.Setting("resize.pins"));
        Assert.AreEqual(Settings(plain.Session), Settings(harness.Session));
    }

    [TestMethod]
    public void NoModelIsMadeForAKindOfValueThePanelDoesNotKnow()
    {
        var host = new RecordingHost();

        Assert.IsNull(ValueModels.Create(PinSpec(), host, new SettingValue()));
        Assert.IsNull(ValueModels.KeyOf(new SettingValue()));
        Assert.IsNull(ValueModels.Create(
            FutureSpec(WithUnknownKinds()),
            host,
            new SettingValue.SwitchValue { Key = "future.gauge", Value = true }));
        Assert.IsNull(ValueModels.Create(
            PinSpec(),
            host,
            new SettingValue.SwitchValue { Key = "resize.pins", Value = true }));
    }

    private static int Settings(SettingsSession session) =>
        session.Pages.SelectMany(page => page.Groups).SelectMany(group => group.Settings).Count();

    private static ResizePin Pin(string job, float cores) =>
        new() { Job = job.Contains('|', StringComparison.Ordinal) ? job : $"{job}|", Cores = cores };

    private static PinListModel Model(params ResizePin[] pins) => Model(new RecordingHost(), pins);

    private static PinListModel Model(RecordingHost host, params ResizePin[] pins) =>
        new(PinSpec(), host, pins);

    private static SettingSpec PinSpec() => FakeSettingsClient.FixtureState().Spec.Pages
        .SelectMany(page => page.Groups)
        .SelectMany(group => group.Settings)
        .Single(spec => spec.Key == "resize.pins");

    private static SettingSpec FutureSpec(SettingsState state) => state.Spec.Pages
        .SelectMany(page => page.Groups)
        .SelectMany(group => group.Settings)
        .Single(spec => spec.Key == "future.gauge");

    // The fixture's state with two settings from a newer allotd: a control and a value of kinds
    // this build does not know, and a pin list that holds a value of one.
    private static SettingsState WithUnknownKinds()
    {
        var root = JsonNode.Parse(Fixtures.Read("settings-state.json"))!.AsObject();
        var group = root["spec"]!["pages"]!.AsArray()[0]!["groups"]!.AsArray()[0]!;
        group["settings"]!.AsArray().Add(JsonNode.Parse(
            """
            {"key":"future.gauge","label":"Gauge","help":"","control":{"kind":"gauge","max":3},
            "advanced":false,"needs_restart":false,"platforms":[]}
            """));
        group["settings"]!.AsArray().Add(JsonNode.Parse(
            """
            {"key":"future.pins_like","label":"Pins","help":"","control":{"kind":"pin_list",
            "fields":[{"key":"job","label":"Job","help":"","control":{"kind":"text"},
            "advanced":false,"needs_restart":false,"platforms":[]}]},
            "advanced":false,"needs_restart":false,"platforms":[]}
            """));
        root["values"]!.AsArray().Add(JsonNode.Parse(
            """{"kind":"pins_value","key":"future.pins_like","value":[]}"""));
        root["values"]!.AsArray().Add(JsonNode.Parse(
            """{"kind":"gauge_value","key":"future.gauge","value":2}"""));
        return JsonSerializer.Deserialize(
            root.ToJsonString(),
            ContractJsonContext.Default.SettingsState)!;
    }

    private static async Task<Harness> LoadAsync(SettingsState? state = null)
    {
        var client = new FakeSettingsClient();
        if (state is not null)
        {
            client.State = state;
        }

        var timers = new FakeSessionTimers();
        var session = new SettingsSession(
            client, timers, Platform.Windows, _ => Task.FromResult<string?>(null));
        await session.RefreshAsync();
        return new Harness(session, client, timers);
    }

    private static T As<T>(ValueModel? model)
        where T : ValueModel
    {
        Assert.IsNotNull(model);
        Assert.IsInstanceOfType<T>(model);
        return (T)model;
    }

    private sealed record Harness(
        SettingsSession Session,
        FakeSettingsClient Client,
        FakeSessionTimers Timers)
    {
        /// <summary>
        /// Lets a save in flight finish, fires the burst timer, and lets that save finish.
        /// </summary>
        public void Fire()
        {
            Client.CompleteAll();
            Timers.FireAll();
            Client.CompleteAll();
        }
    }

    private sealed class RecordingHost : IValueHost
    {
        public List<Change> Changes { get; } = [];

        public bool? SwitchOf(string key) => null;

        public double? NumberOf(string key) => null;

        public IReadOnlyList<SizeRow>? RowsOf(string key) => null;

        public string LabelOf(string key) => key;

        public void Edited(ValueModel model, IReadOnlyList<Change> changes, bool now) =>
            Changes.AddRange(changes);
    }
}
