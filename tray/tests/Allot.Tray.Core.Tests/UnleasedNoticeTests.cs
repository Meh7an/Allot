using System.Text.Json;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;
using Allot.Tray.Core.Notifications;
using Allot.Tray.Core.Samples;
using Allot.Tray.Core.Settings;
using Allot.Tray.Core.Tests.Support;
using Allot.Tray.Core.ViewModels;

namespace Allot.Tray.Core.Tests;

/// <summary>
/// The No lease line, the strip's measurement gaps and the Work with no lease toast, on the
/// <c>ui-state-unleased</c> fixture: APP runs lease 71 with two gaps, TRAINER has a told notice
/// and IDLE an untold one.
/// </summary>
[TestClass]
public sealed class UnleasedNoticeTests
{
    private const string Trainer = "b81d44f0-5a3e-4d2b-9c61-0e7f2a9d3c15";
    private const string IdleSession = "7c19e2aa-0d4b-4c8f-b3e5-9a6f2d1c8e47";

    private static readonly NotificationToggles On = new() { UnleasedLoad = true };

    private readonly ManualTimeProvider _time = new();

    [TestMethod]
    public void NoLeaseLineListsTheSessionsWithAnUnleasedNotice()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Running, Fixture());

        var line = snapshot.Unleased;
        Assert.IsNotNull(line);
        Assert.AreEqual("No lease · 2", line.Label);
        Assert.AreEqual("b81d44f0  7c19e2aa", line.Ids);
        Assert.AreEqual("", line.Usage);
        string[] expected =
        [
            "b81d44f0 · ml-trainer · about 3.5 cores for 4 min · python.exe · Claude was told",
            "7c19e2aa · about 2.3 cores for 1 min · Claude not told yet",
        ];
        CollectionAssert.AreEqual(expected, line.Details.ToArray());
        Assert.IsNull(snapshot.Idle);
    }

    [TestMethod]
    public void NoLeaseLineShowsUsageForASingleSession()
    {
        var state = Fixture();
        state = state with
        {
            Sessions = [.. state.Sessions.Where(session => session.Session != IdleSession)],
        };

        var line = FlyoutSnapshot.From(ServiceStatus.Running, state).Unleased;

        Assert.IsNotNull(line);
        Assert.AreEqual("No lease · 1", line.Label);
        Assert.AreEqual("b81d44f0", line.Ids);
        Assert.AreEqual("3.3 cores · 5.0 GB", line.Usage);
        Assert.HasCount(1, line.Details);
    }

    [TestMethod]
    public void IdleLineLeavesOutTheSessionsOnTheNoLeaseLine()
    {
        var state = Fixture();
        state = state with
        {
            Sessions =
            [
                .. state.Sessions,
                Handoff.Session("a1b2c3d4-0000-4000-8000-000000000000", null, 0.2f, 512),
            ],
        };

        var snapshot = FlyoutSnapshot.From(ServiceStatus.Running, state);

        Assert.AreEqual(
            new IdleLine("Idle · 1", "a1b2c3d4", "0.2 cores · 0.5 GB"),
            snapshot.Idle);
        Assert.AreEqual("No lease · 2", snapshot.Unleased?.Label);
    }

    [TestMethod]
    public void QueuedLeaseDoesNotCoverUnleasedLoad()
    {
        var waiting = Handoff.State(wait: ["npm"]);
        var session = waiting.Sessions.Single();
        var notice = new SessionNotice
        {
            AtMs = waiting.GeneratedAtMs,
            Id = 5,
            Kind = NoticeKind.UnleasedLoad,
            Load = new UnleasedLoad { Cores = 2, SinceMs = waiting.GeneratedAtMs - 300_000 },
            Session = session.Session,
        };
        var state = waiting with { Sessions = [session with { Unleased = notice }] };

        var snapshot = FlyoutSnapshot.From(ServiceStatus.Running, state);

        Assert.AreEqual("No lease · 1", snapshot.Unleased?.Label);
        Assert.AreEqual("77a0e5d2", snapshot.Unleased?.Ids);
        Assert.AreEqual(
            "77a0e5d2 · customer-portal-monorepo-experimental · about 2 cores for 5 min · "
                + "Claude not told yet",
            snapshot.Unleased?.Details.Single());
    }

    [TestMethod]
    public void NoLeaseLineStaysInLastKnownState()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Stopped, Fixture());

        Assert.IsTrue(snapshot.IsLastKnown);
        Assert.AreEqual("No lease · 2", snapshot.Unleased?.Label);
    }

    [TestMethod]
    public void NoLeaseLineIsAbsentWithoutNotices()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Running, Handoff.State(run: ["cargo"]));

        Assert.IsNull(snapshot.Unleased);
    }

    [TestMethod]
    public void StripNamesEveryMeasurementGapOfItsSession()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Running, Fixture());

        var strip = snapshot.Groups.Single().Jobs.Single().Session;

        Assert.AreEqual(
            "Measurement may be incomplete: pwsh.exe left the session's job, so what it starts "
                + "is missed; wsl.exe may run work outside the session",
            strip.Gaps);
    }

    [TestMethod]
    public void StripHasNoGapTextWithoutGaps()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Running, Handoff.State(run: ["cargo"]));

        Assert.AreEqual("", snapshot.Groups[0].Jobs[0].Session.Gaps);
    }

    [TestMethod]
    public void GapTextsFallBackToGenericNamesAndDropDuplicates()
    {
        MeasurementGap[] gaps =
        [
            new() { Cause = GapCause.NoHolderJob },
            new() { Cause = GapCause.LeftJob },
            new() { Cause = GapCause.LeftJob },
            new() { Cause = GapCause.Launcher },
            new() { Cause = GapCause.Unknown },
        ];

        Assert.AreEqual(
            "Measurement may be incomplete: the session is not in a job, so work that leaves "
                + "its tree is missed; a process left the session's job, so what it starts is "
                + "missed; a launcher may run work outside the session; allotd reports a cause "
                + "this panel does not know",
            Format.Gaps(gaps));
        Assert.AreEqual("", Format.Gaps([]));
    }

    [TestMethod]
    public void NoLeaseRowSplitsTooltipAndAccessibleName()
    {
        var line = FlyoutSnapshot.From(ServiceStatus.Running, Fixture()).Unleased!;

        var row = new UnleasedRow(line);

        Assert.AreEqual("unleased", row.Key);
        Assert.AreEqual(string.Join('\n', line.Details), row.Tooltip);
        Assert.AreEqual($"No lease · 2: {string.Join("; ", line.Details)}", row.AccessibleName);
    }

    [TestMethod]
    public void ToastIsOffByDefault()
    {
        Assert.IsFalse(new NotificationToggles().UnleasedLoad);
        Assert.IsTrue(
            PanelToggles.Notifications.Any(toggle => toggle.Label == "Work with no lease"));

        var rules = new ToastRules(_time);
        _ = Poll(rules, Quiet(), new NotificationToggles());
        var update = Poll(rules, Fixture(), new NotificationToggles());
        var later = Poll(rules, Fixture(), On);

        Assert.IsEmpty(update.Show);
        Assert.IsEmpty(later.Show);
    }

    [TestMethod]
    public void ToastFiresOncePerNewNoticeWithItsText()
    {
        var rules = new ToastRules(_time);
        _ = Poll(rules, Quiet(), On);

        var update = Poll(rules, Fixture(), On);
        var again = Poll(rules, Fixture(), On);

        Assert.AreEqual(
            new ToastMessage(
                ToastKind.UnleasedLoad,
                "unleased-22",
                "b81d44f0 is busy with no lease",
                "About 3.5 cores for 1 min · python.exe · ml-trainer",
                update.Show[0].Buttons,
                null),
            update.Show[0]);
        Assert.AreEqual(
            new ToastMessage(
                ToastKind.UnleasedLoad,
                "unleased-23",
                "7c19e2aa is busy with no lease",
                "About 2.3 cores for 1 min",
                update.Show[1].Buttons,
                null),
            update.Show[1]);
        Assert.HasCount(2, update.Show);
        Assert.IsEmpty(update.Show[0].Buttons);
        Assert.IsEmpty(again.Show);
    }

    [TestMethod]
    public void ToastNeverFiresForTheBaselineOrLastKnownState()
    {
        var rules = new ToastRules(_time);

        var baseline = Poll(rules, Fixture(), On);
        var again = Poll(rules, Fixture(), On);
        var stopped = rules.Observe(ServiceStatus.Stopped, null, Fixture(), On, false);

        Assert.IsEmpty(baseline.Show);
        Assert.IsEmpty(again.Show);
        // The stop raises its own Service stopped toast, and nothing about unleased load.
        Assert.IsTrue(stopped.Show.All(toast => toast.Kind != ToastKind.UnleasedLoad));
    }

    [TestMethod]
    public void ToastSkipsNoticesOfAKindThisBuildDoesNotKnow()
    {
        var rules = new ToastRules(_time);
        _ = Poll(rules, Quiet(), On);

        var update = Poll(rules, Decode(FixtureJson("unleased_load", "rescheduled")), On);

        Assert.IsEmpty(update.Show);
    }

    [TestMethod]
    public void UnknownKindAndGapCauseDecodeAsUnknown()
    {
        var json = FixtureJson("unleased_load", "rescheduled").Replace(
            "\"cause\": \"left_job\"",
            "\"cause\": \"teleport\"",
            StringComparison.Ordinal);

        var state = JsonSerializer.Deserialize(json, ContractJsonContext.Default.UiState);

        Assert.IsNotNull(state);
        Assert.AreEqual(NoticeKind.Unknown, state.Sessions[1].Unleased?.Kind);
        Assert.AreEqual(NoticeKind.Unknown, state.Sessions[2].Unleased?.Kind);
        Assert.IsTrue(state.SessionNotices.All(notice => notice.Kind == NoticeKind.Unknown));
        Assert.AreEqual(GapCause.Unknown, state.Sessions[0].Gaps[0].Cause);
        Assert.AreEqual(GapCause.Launcher, state.Sessions[0].Gaps[1].Cause);
        Assert.AreEqual(
            "Measurement may be incomplete: allotd reports a cause this panel does not know; "
                + "wsl.exe may run work outside the session",
            FlyoutSnapshot.From(ServiceStatus.Running, state).Groups.Single().Jobs.Single()
                .Session.Gaps);
    }

    [TestMethod]
    public void FixtureKeepsItsNoticesAndGaps()
    {
        var state = Fixture();

        Assert.AreEqual(NoticeKind.UnleasedLoad, state.Sessions[1].Unleased?.Kind);
        Assert.AreEqual(Trainer, state.Sessions[1].Unleased?.Session);
        Assert.IsNotNull(state.Sessions[1].Unleased?.DeliveredAtMs);
        Assert.IsNull(state.Sessions[2].Unleased?.DeliveredAtMs);
        Assert.IsNull(state.Sessions[0].Unleased);
        Assert.HasCount(2, state.Sessions[0].Gaps);
        Assert.IsEmpty(state.Sessions[1].Gaps);
        Assert.HasCount(2, state.SessionNotices);
    }

    // The first poll of the toast tests: the fixture's state without its notices, as allotd served
    // it before they were raised.
    private static UiState Quiet() =>
        Fixture() with
        {
            Sessions = [.. Fixture().Sessions.Select(session => session with { Unleased = null })],
            SessionNotices = [],
        };

    private static ToastUpdate Poll(ToastRules rules, UiState live, NotificationToggles toggles) =>
        rules.Observe(ServiceStatus.Running, live, live, toggles, false);

    private static UiState Fixture() => Decode(Fixtures.Read("ui-state-unleased.json"));

    private static string FixtureJson(string from, string to) =>
        Fixtures.Read("ui-state-unleased.json")
            .Replace($"\"kind\": \"{from}\"", $"\"kind\": \"{to}\"", StringComparison.Ordinal);

    private static UiState Decode(string json) =>
        JsonSerializer.Deserialize(json, ContractJsonContext.Default.UiState)!;
}
