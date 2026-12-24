using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;
using Allot.Tray.Core.Flyout;
using Allot.Tray.Core.Links;
using Allot.Tray.Core.Samples;
using Allot.Tray.Core.ViewModels;

namespace Allot.Tray.Core.Tests;

// The card's two links as the flyout binds them: which texts are links, their Narrator and
// tooltip words, the failure note, and whether the flyout closes after a click.
[TestClass]
public sealed class JobCardLinksTests
{
    private static readonly HostProcess[] TerminalChain =
    [
        new() { Pid = 4120, StartTime = 1_766_400_000, Name = "claude.exe" },
        new() { Pid = 3988, StartTime = 1_766_399_990, Name = "pwsh.exe" },
        new() { Pid = 2210, StartTime = 1_766_399_000, Name = "WindowsTerminal.exe" },
    ];

    [TestMethod]
    public void ARunningJobWithAChainAndAnOpenableFolderHasBothLinks()
    {
        var card = Card(Running(), "cargo");

        Assert.AreEqual(new JobLinks(true, true), card.Links);
        Assert.IsTrue(card.CommandIsLink);
        Assert.IsTrue(card.FolderIsLink);
        Assert.HasCount(3, card.HostChain);
        Assert.AreEqual("Show app", card.CommandHelp);
        Assert.AreEqual($"Open in File Explorer, {card.ProjectPath}", card.ProjectHelp);
    }

    [TestMethod]
    public void ARunningJobWithoutAChainHasAPlainCommand()
    {
        var card = Card(Running(chain: []), "cargo");

        Assert.IsFalse(card.CommandIsLink);
        Assert.IsTrue(card.FolderIsLink);
        Assert.AreEqual("", card.CommandHelp);
    }

    [TestMethod]
    public void AQueuedRequestHasOnlyItsFolderLink()
    {
        var state = Running();
        Openable(state);

        var card = Card(state, "npm");

        Assert.AreEqual(new JobLinks(false, true), card.Links);
        Assert.IsEmpty(card.HostChain);
    }

    [TestMethod]
    public void AFolderWithoutTheOpenableFlagIsPlainText()
    {
        var card = Card(Running(openable: false), "cargo");

        Assert.IsTrue(card.CommandIsLink);
        Assert.IsFalse(card.FolderIsLink);
        Assert.AreEqual("", card.ProjectHelp);
    }

    [TestMethod]
    public void AStripShowingTheLeaseCwdIsNeverALink()
    {
        var state = Running() with { Sessions = [] };

        var card = Card(state, "cargo");

        Assert.AreNotEqual("", card.ProjectPath);
        Assert.IsFalse(card.FolderIsLink);
    }

    [TestMethod]
    public void LastKnownStateHasNoCommandLink()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Stopped, Running());

        var card = Rows(snapshot).Single(row => row.LeaseId == Handoff.LeaseId("cargo"));

        Assert.IsFalse(card.CommandIsLink);
        Assert.IsTrue(card.FolderIsLink);
    }

    [TestMethod]
    public void AStoppedJobHasNoCommandLink()
    {
        var snapshot = FlyoutSnapshot.From(
            ServiceStatus.Running, Running(), Handoff.Stops("c-killed"));

        var card = Rows(snapshot).Single(row => row.LeaseId == Handoff.LeaseId("cargo"));

        Assert.IsTrue(card.IsEnded);
        Assert.IsFalse(card.CommandIsLink);
        Assert.IsTrue(card.FolderIsLink);
    }

    [TestMethod]
    [DataRow(true)]
    [DataRow(false)]
    public void AFinishedBenchmarkWithoutASessionFollowsItsRunsFlag(bool openable)
    {
        var state = Handoff.State(bench: "done") with
        {
            Sessions = [],
            Recent = [Handoff.FinishedBenchmark() with { CwdOpenable = openable }],
        };

        var card = Card(state, "bench");

        Assert.AreEqual(new JobLinks(false, openable), card.Links);
    }

    [TestMethod]
    public void AppGoneTurnsTheCommandPlainUntilTheNextUpdate()
    {
        var state = Running();
        var card = Card(state, "cargo");
        var changed = Changes(card);

        _ = card.ShowNote(LinkText.Note(BringOutcome.Gone, "Terminal"), appGone: true);

        Assert.IsFalse(card.CommandIsLink);
        Assert.AreEqual("Terminal is no longer running", card.Note);
        Assert.IsTrue(card.HasNote);
        CollectionAssert.IsSubsetOf(
            new[] { nameof(JobCardRow.CommandIsLink), nameof(JobCardRow.HasNote) }, changed);

        card.Update(Card(state, "cargo"));

        Assert.IsTrue(card.CommandIsLink);
    }

    [TestMethod]
    public void ANoteClearsOnlyWithTheTokenOfTheLatestNote()
    {
        var card = Card(Running(), "cargo");

        var first = card.ShowNote(LinkText.Note(BringOutcome.NoWindow, null));
        var second = card.ShowNote(LinkText.Note(BringOutcome.NoWindow, null));
        card.ClearNote(first);

        Assert.AreEqual("The app has no window to show", card.Note);

        card.ClearNote(second);

        Assert.IsFalse(card.HasNote);
        Assert.IsTrue(card.CommandIsLink);
    }

    [TestMethod]
    public void TheAppNameStaysAcrossUpdates()
    {
        var state = Running();
        var card = Card(state, "cargo");

        card.SetAppName("Terminal");
        card.Update(Card(state, "cargo"));

        Assert.AreEqual("Show Terminal", card.ShowText);
        Assert.AreEqual("Show Terminal", card.CommandHelp);
    }

    [TestMethod]
    public void AnUpdateThatChangesNothingRaisesNoLinkChange()
    {
        var state = Running();
        var card = Card(state, "cargo");
        var changed = Changes(card);

        card.Update(Card(state, "cargo"));

        CollectionAssert.DoesNotContain(changed, nameof(JobCardRow.CommandIsLink));
        CollectionAssert.DoesNotContain(changed, nameof(JobCardRow.FolderIsLink));
        CollectionAssert.DoesNotContain(changed, nameof(JobCardRow.ProjectHelp));
    }

    [TestMethod]
    [DataRow("Terminal", "Windows Terminal Host", "Terminal")]
    [DataRow(null, "Claude", "Claude")]
    [DataRow(" ", " Code ", "Code")]
    [DataRow(null, null, null)]
    [DataRow("", "", null)]
    public void TheStartMenuNameWinsOverTheFileDescription(
        string? startMenu, string? description, string? expected)
    {
        Assert.AreEqual(expected, LinkText.AppName(startMenu, description));
    }

    [TestMethod]
    public void NotesFollowTheDesign()
    {
        Assert.AreEqual("", LinkText.Note(BringOutcome.Shown, "Terminal"));
        Assert.AreEqual(
            "Claude has no window to show", LinkText.Note(BringOutcome.NoWindow, "Claude"));
        Assert.AreEqual("The app is no longer running", LinkText.Note(BringOutcome.Gone, null));
        Assert.AreEqual("", LinkText.Note(FolderOutcome.Opened, "allot"));
        Assert.AreEqual(
            "The folder allot no longer exists", LinkText.Note(FolderOutcome.Missing, "allot"));
        Assert.AreEqual("Couldn't open allot", LinkText.Note(FolderOutcome.Failed, "allot"));
    }

    [TestMethod]
    public void TheFlyoutClosesAfterALinkWorksUnlessKeptOpen()
    {
        var behavior = Opened();
        Assert.IsTrue(behavior.LinkActed(succeeded: true));
        Assert.IsFalse(behavior.IsOpen);

        behavior = Opened();
        Assert.IsFalse(behavior.LinkActed(succeeded: false));
        Assert.IsTrue(behavior.IsOpen);

        behavior = Opened();
        behavior.SetStayOpen(true);
        behavior.SetPinned(true);
        Assert.IsFalse(behavior.LinkActed(succeeded: true));
        Assert.IsTrue(behavior.IsOpen);
    }

    [TestMethod]
    public void AMenuItemThatWorksClosesTheFlyoutAndItsMenu()
    {
        var behavior = Opened();
        behavior.MenuOpen = true;

        Assert.IsTrue(behavior.LinkActed(succeeded: true));
        Assert.IsFalse(behavior.MenuOpen);
    }

    private static FlyoutBehavior Opened()
    {
        var behavior = new FlyoutBehavior(TimeSpan.FromMilliseconds(300));
        _ = behavior.Open();
        return behavior;
    }

    private static UiState Running(HostProcess[]? chain = null, bool openable = true)
    {
        var state = Handoff.State(run: ["cargo"], wait: ["npm"]);
        state.Active[0].HostChain = chain ?? TerminalChain;
        if (openable)
        {
            Openable(state);
        }

        return state;
    }

    private static void Openable(UiState state)
    {
        foreach (var session in state.Sessions)
        {
            session.CwdOpenable = true;
        }
    }

    private static JobCardRow Card(UiState state, string job) =>
        Rows(FlyoutSnapshot.From(ServiceStatus.Running, state))
            .Single(row => row.LeaseId == Handoff.LeaseId(job));

    private static IEnumerable<JobCardRow> Rows(FlyoutSnapshot snapshot) =>
        snapshot.Groups.SelectMany(group => group.Jobs).Select(job => new JobCardRow(job));

    private static List<string> Changes(JobCardRow card)
    {
        var changed = new List<string>();
        card.PropertyChanged += (_, args) => changed.Add(args.PropertyName ?? "");
        return changed;
    }
}
