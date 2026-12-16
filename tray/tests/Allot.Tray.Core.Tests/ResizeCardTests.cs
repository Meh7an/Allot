using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;
using Allot.Tray.Core.Samples;
using Allot.Tray.Core.ViewModels;

namespace Allot.Tray.Core.Tests;

/// <summary>
/// The resize line and answer strip of a running card, and the answer states a flyout keeps per
/// lease: Sending, refused and answered.
/// </summary>
[TestClass]
public sealed class ResizeCardTests
{
    private const string Reservation = "cargo.exe 18244 · 3.5 of 8 cores · 4 GB";

    private static readonly long Cargo = Handoff.LeaseId("cargo");

    [TestMethod]
    public void LoweredShowsTheChangeWhatWasUsedAndWhen()
    {
        var card = CardOf(Resized(Lowered()));

        Assert.AreEqual("Lowered 8 → 3.5 cores · used ~2.6", card.Detail);
        Assert.AreEqual($"{Reservation}\nLowered by allotd 2 min ago", card.DetailTooltip);
        Assert.AreEqual(DetailIcon.Resize, card.Icon);
        Assert.AreEqual("3:06 / ~5:00", card.Time);
        Assert.AreEqual(CardAction.Kill, card.Action);
    }

    [TestMethod]
    public void LoweredWithoutAMeasurementLeavesTheUsedPartOut()
    {
        var card = CardOf(Resized(Lowered(measured: null)));

        Assert.AreEqual("Lowered 8 → 3.5 cores", card.Detail);
    }

    [TestMethod]
    public void RaisedShowsTheChangeAndWhatWasUsed()
    {
        var card = CardOf(Resized(Lowered(ResizeCause.MeasuredAbove, 4, 6, 6.4f)));

        Assert.AreEqual("Raised 4 → 6 cores · used ~6.4", card.Detail);
        StringAssert.EndsWith(card.DetailTooltip, "\nRaised by allotd 2 min ago");
    }

    [TestMethod]
    [DataRow(ResizeCause.AskedMore)]
    [DataRow(ResizeCause.Kept)]
    [DataRow(ResizeCause.Pinned)]
    [DataRow(ResizeCause.Unknown)]
    public void AnyOtherCauseIsPlainlyResized(ResizeCause cause)
    {
        var card = CardOf(Resized(Lowered(cause)));

        Assert.AreEqual("Resized 8 → 3.5 cores", card.Detail);
        StringAssert.EndsWith(card.DetailTooltip, "\nResized by allotd 2 min ago");
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void HeldReadsKeptAndSaysAllotdStopped()
    {
        var card = CardOf(Resized(Lowered(hold: ResizeHold.Held)));

        Assert.AreEqual("Kept at 3.5 cores · 4 GB", card.Detail);
        Assert.AreEqual($"{Reservation}\nallotd no longer resizes this run", card.DetailTooltip);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void PinnedReadsPinnedAndSaysEveryRunReservesIt()
    {
        var card = CardOf(Resized(Lowered(hold: ResizeHold.Pinned)));

        Assert.AreEqual("Pinned at 3.5 cores · 4 GB", card.Detail);
        Assert.AreEqual(
            $"{Reservation}\nEvery run of this job reserves its pinned size",
            card.DetailTooltip);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void HeldWithoutAResizeStillShows()
    {
        var card = CardOf(Resized(Lowered(hold: ResizeHold.Pinned) with { Resizes = [] }));

        Assert.AreEqual("Pinned at 3.5 cores · 4 GB", card.Detail);
    }

    [TestMethod]
    public void AnUnknownHoldIsPlainlyResizedWithoutAStrip()
    {
        var card = CardOf(Resized(Lowered(hold: ResizeHold.Unknown)));

        Assert.AreEqual("Resized 8 → 3.5 cores", card.Detail);
        Assert.AreEqual(Reservation, card.DetailTooltip);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void WithoutAResizeOrAHoldTheCardReadsAsBefore()
    {
        var card = CardOf(Resized(Lowered() with { Resizes = [] }));

        Assert.AreEqual(Reservation, card.Detail);
        Assert.AreEqual(Reservation, card.DetailTooltip);
        Assert.AreEqual(DetailIcon.None, card.Icon);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void AMeasuredResizeOffersMoreKeepAndPin()
    {
        var strip = CardOf(Resized(Lowered())).Answers;

        Assert.IsNotNull(strip);
        Assert.AreEqual(
            new AnswerButton(
                ResizeAnswer.More,
                "More",
                "More cores for cargo.exe",
                "Grow to 8 cores as room allows, and stop resizing this run"),
            strip.More);
        Assert.AreEqual(
            new AnswerButton(
                ResizeAnswer.Keep,
                "Keep",
                "Keep cargo.exe at 8 cores",
                "Go back to 8 cores as room allows, and stop resizing this run"),
            strip.Keep);
        Assert.AreEqual(
            new AnswerButton(
                ResizeAnswer.Pin,
                "Pin 8 cores · 4 GB",
                "Pin cargo.exe to 8 cores and 4 GB of RAM",
                "Every run of this job reserves 8 cores and 4 GB of RAM and is never lowered"),
            strip.Pin);
    }

    [TestMethod]
    [DataRow(ResizeCause.MeasuredAbove, 2048UL, 4096UL, 3482UL, "Raised 2 → 4 GB · used up to 3.4")]
    [DataRow(ResizeCause.MeasuredBelow, 4096UL, 2048UL, 922UL, "Lowered 4 → 2 GB · used up to 0.9")]
    [DataRow(ResizeCause.MeasuredAbove, 2048UL, 4096UL, null, "Raised 2 → 4 GB")]
    [DataRow(ResizeCause.AskedMore, 2048UL, 4096UL, null, "Resized 2 → 4 GB")]
    public void AResizeOfRamAloneNamesOnlyRam(
        ResizeCause cause,
        ulong from,
        ulong to,
        ulong? peak,
        string expected)
    {
        var card = CardOf(Resized(WithRam(Lowered(cause, 8, 8, null), from, to, peak)));

        Assert.AreEqual(expected, card.Detail);
        StringAssert.EndsWith(
            card.DetailTooltip,
            $"\n{expected[..expected.IndexOf(' ', StringComparison.Ordinal)]} by allotd 2 min ago");
    }

    [TestMethod]
    public void CoresAndRamGoingDifferentWaysEachTakeTheirVerb()
    {
        var lowered = CardOf(Resized(WithRam(
            Lowered(ResizeCause.MeasuredAbove), 2048, 4096, 3482)));
        var raised = CardOf(Resized(WithRam(
            Lowered(ResizeCause.MeasuredAbove, 4, 6, 6.4f), 4096, 2048, 1229)));

        Assert.AreEqual("Lowered 8 → 3.5 cores · raised 2 → 4 GB", lowered.Detail);
        Assert.AreEqual(
            $"{Reservation}\nResized by allotd 2 min ago"
                + "\nUsed about 2.6 cores and up to 3.4 GB of RAM",
            lowered.DetailTooltip);
        Assert.AreEqual("Raised 4 → 6 cores · lowered 4 → 2 GB", raised.Detail);
    }

    [TestMethod]
    public void CoresAndRamGoingTheSameWayShareTheVerb()
    {
        var card = CardOf(Resized(WithRam(Lowered(measured: null), 4096, 2048, 1229)));

        Assert.AreEqual("Lowered 8 → 3.5 cores · 4 → 2 GB", card.Detail);
        StringAssert.EndsWith(
            card.DetailTooltip,
            "\nLowered by allotd 2 min ago\nUsed up to 1.2 GB of RAM");
    }

    [TestMethod]
    public void AnAnswerThatChangedBothIsPlainlyResized()
    {
        var card = CardOf(Resized(WithRam(Lowered(ResizeCause.AskedMore, 4, 8), 2048, 4096, null)));

        Assert.AreEqual("Resized 4 → 8 cores · 2 → 4 GB", card.Detail);
        StringAssert.EndsWith(card.DetailTooltip, "\nResized by allotd 2 min ago");
    }

    [TestMethod]
    public void MoreShowsWhenOnlyRamIsShort()
    {
        var lease = WithRam(Lowered(ResizeCause.MeasuredAbove, 8, 8, null), 1024, 2048, 2000);

        var strip = CardOf(Resized(lease with { AskedRamMb = 4096 })).Answers;

        Assert.IsNotNull(strip);
        Assert.AreEqual(
            new AnswerButton(
                ResizeAnswer.More,
                "More",
                "More RAM for cargo.exe",
                "Grow to 4 GB of RAM as room allows, and stop resizing this run"),
            strip.More);
        Assert.AreEqual("Keep cargo.exe at 1 GB of RAM", strip.Keep.Name);
        Assert.AreEqual(
            "Go back to 1 GB of RAM as room allows, and stop resizing this run",
            strip.Keep.Tooltip);
        Assert.AreEqual("Pin 8 cores · 4 GB", strip.Pin.Label);
    }

    [TestMethod]
    public void MoreAndKeepNameBothWhenBothChangedAndAreShort()
    {
        var lease = WithRam(Lowered(), 4096, 2048, 1229) with { AskedRamMb = 4096 };

        var strip = CardOf(Resized(lease)).Answers;

        Assert.IsNotNull(strip?.More);
        Assert.AreEqual("More cores and RAM for cargo.exe", strip.More.Name);
        Assert.AreEqual(
            "Grow to 8 cores and 4 GB of RAM as room allows, and stop resizing this run",
            strip.More.Tooltip);
        Assert.AreEqual("Keep cargo.exe at 8 cores and 4 GB of RAM", strip.Keep.Name);
    }

    [TestMethod]
    public void ALeaseWithoutAskedRamAsksForWhatItHolds()
    {
        var lease = WithRam(Lowered(ResizeCause.MeasuredAbove, 8, 8, null), 1024, 2048, 2000);

        var strip = CardOf(Resized(lease with { AskedRamMb = null })).Answers;

        Assert.IsNotNull(strip);
        Assert.IsNull(strip.More);
        Assert.AreEqual("Pin 8 cores · 2 GB", strip.Pin.Label);
    }

    [TestMethod]
    public void ALeaseWithoutRamNamesCoresOnly()
    {
        var lease = Lowered();
        lease = lease with
        {
            Profile = lease.Profile with { RamMb = 0 },
            AskedRamMb = null,
        };

        Assert.AreEqual("Pin 8 cores", CardOf(Resized(lease)).Answers?.Pin.Label);
        Assert.AreEqual(
            "Kept at 3.5 cores",
            CardOf(Resized(lease with { ResizeHold = ResizeHold.Held })).Detail);
    }

    [TestMethod]
    public void ARunShortOfBothLeavesThePidToTheTooltip()
    {
        var lease = Lowered() with { Resizes = [], AskedRamMb = 4096 };
        lease = lease with { Profile = lease.Profile with { RamMb = 2048 } };

        var card = CardOf(Resized(lease));

        Assert.AreEqual("cargo.exe · 3.5 of 8 cores · 2 of 4 GB", card.Detail);
        Assert.AreEqual("cargo.exe 18244 · 3.5 of 8 cores · 2 of 4 GB", card.DetailTooltip);
    }

    [TestMethod]
    public void ARunShortOfRamAloneKeepsThePid()
    {
        var lease = Lowered(to: 8) with { Resizes = [], AskedRamMb = 4096 };
        lease = lease with { Profile = lease.Profile with { RamMb = 2048 } };

        Assert.AreEqual(
            "cargo.exe 18244 · 8 cores · 2 of 4 GB",
            CardOf(Resized(lease)).Detail);
    }

    [TestMethod]
    public void MoreIsHiddenWhenTheJobHoldsWhatItAsked()
    {
        var strip = CardOf(Resized(Lowered() with { AskedCores = 3.5f })).Answers;

        Assert.IsNotNull(strip);
        Assert.IsNull(strip.More);
        Assert.AreEqual("Pin 3.5 cores · 4 GB", strip.Pin.Label);
        Assert.AreEqual("Keep cargo.exe at 8 cores", strip.Keep.Name);
    }

    [TestMethod]
    public void ALeaseWithoutAskedCoresAsksForWhatItHolds()
    {
        var strip = CardOf(Resized(Lowered() with { AskedCores = null })).Answers;

        Assert.IsNotNull(strip);
        Assert.IsNull(strip.More);
        Assert.AreEqual("Pin 3.5 cores · 4 GB", strip.Pin.Label);
    }

    [TestMethod]
    public void TheNameIsTheLabelWithoutAProcess()
    {
        var state = Resized(Lowered());
        state = state with { Active = [state.Active[0] with { Process = null }] };

        var strip = CardOf(state).Answers;

        Assert.IsNotNull(strip);
        Assert.AreEqual("Keep cargo build --release at 8 cores", strip.Keep.Name);
    }

    [TestMethod]
    public void WithoutMinimumCoresTheLineShowsButNoStrip()
    {
        var card = CardOf(Resized(Lowered() with { MinCores = null }));

        Assert.AreEqual("Lowered 8 → 3.5 cores · used ~2.6", card.Detail);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void ABenchmarkHasNeitherLineNorStrip()
    {
        var state = Handoff.State(bench: "run");
        var job = state.Active[0];
        var lowered = Lowered();
        state = state with
        {
            Active =
            [
                job with
                {
                    Lease = job.Lease with
                    {
                        Profile = job.Lease.Profile with { Cores = 3.5f },
                        AskedCores = 8,
                        MinCores = 4,
                        Resizes = lowered.Resizes,
                    },
                },
            ],
        };

        var card = Item(state).Card;

        Assert.IsNull(card.Answers);
        Assert.AreNotEqual(DetailIcon.Resize, card.Icon);
        Assert.DoesNotContain("Lowered", card.Detail);
    }

    [TestMethod]
    public void LastKnownStateShowsTheOldLineAndNoStrip()
    {
        var snapshot = FlyoutSnapshot.From(ServiceStatus.Stopped, Resized(Lowered()));
        var card = snapshot.Groups.SelectMany(group => group.Jobs).Single().Card;

        StringAssert.Contains(card.Detail, "was at");
        Assert.IsNull(card.Answers);
        Assert.AreEqual(DetailIcon.None, card.Icon);
    }

    [TestMethod]
    public void KillConfirmingKeepsItsOwnLine()
    {
        var stops = new Dictionary<long, StopView>
        {
            [Cargo] = new(StopKind.Kill, StopPhase.Confirming, 3),
        };

        var card = CardOf(Resized(Lowered()), stops);

        Assert.AreEqual("Stops cargo.exe and its child processes", card.Detail);
        Assert.AreEqual(CardAction.Confirm, card.Action);
        Assert.IsNull(card.Answers);
        Assert.AreEqual(DetailIcon.None, card.Icon);
    }

    [TestMethod]
    public void SendingHidesTheStripAndTheKillButton()
    {
        var card = CardOf(Resized(Lowered()), answers: Answers(new AnswerView(AnswerPhase.Sending)));

        Assert.AreEqual("Answering…", card.Detail);
        Assert.AreEqual("", card.DetailTooltip);
        Assert.IsNull(card.Answers);
        Assert.AreEqual(CardAction.None, card.Action);
        Assert.AreEqual("", card.ActionName);
        Assert.IsFalse(card.DetailIsDanger);
    }

    [TestMethod]
    public void AFailedAnswerSaysWhyInRedAndBringsTheStripBack()
    {
        const string why = "lease 42 already holds 8 cores; ask for more than that";
        var card = CardOf(
            Resized(Lowered()),
            answers: Answers(new AnswerView(AnswerPhase.Failed, why)));

        Assert.AreEqual($"Not answered: {why}", card.Detail);
        Assert.AreEqual($"Not answered: {why}", card.DetailTooltip);
        Assert.IsTrue(card.DetailIsDanger);
        Assert.AreEqual($"cargo.exe not answered: {why}", card.Announcement);
        Assert.IsNotNull(card.Answers);
        Assert.AreEqual(CardAction.Kill, card.Action);
    }

    [TestMethod]
    public void AnswersAreIgnoredForLastKnownState()
    {
        var snapshot = FlyoutSnapshot.From(
            ServiceStatus.Stopped,
            Resized(Lowered()),
            answers: Answers(new AnswerView(AnswerPhase.Sending)));

        StringAssert.Contains(
            snapshot.Groups.SelectMany(group => group.Jobs).Single().Card.Detail,
            "was at");
    }

    [TestMethod]
    public void TheRowRaisesChangesForTheStrip()
    {
        var row = new JobCardRow(Item(Resized(Lowered() with { Resizes = [] })));
        var raised = new List<string?>();
        row.PropertyChanged += (_, args) => raised.Add(args.PropertyName);

        row.Update(new JobCardRow(Item(Resized(Lowered()))));

        Assert.IsTrue(row.HasAnswers);
        Assert.IsTrue(row.HasMore);
        Assert.AreEqual("Pin 8 cores · 4 GB", row.PinLabel);
        Assert.AreEqual("Keep cargo.exe at 8 cores", row.KeepName);
        CollectionAssert.Contains(raised, nameof(JobCardRow.HasAnswers));
        CollectionAssert.Contains(raised, nameof(JobCardRow.PinLabel));
    }

    [TestMethod]
    public void APressStartsOneAnswerAtATime()
    {
        var answers = Observed();

        Assert.IsTrue(answers.Press(Cargo, ResizeAnswer.Keep));
        Assert.IsTrue(answers.IsSending(Cargo));
        Assert.AreEqual(new AnswerView(AnswerPhase.Sending), answers.Views[Cargo]);
        Assert.IsFalse(answers.Press(Cargo, ResizeAnswer.Pin), "a second press is ignored");
        Assert.IsFalse(answers.Press(999, ResizeAnswer.Keep), "an unknown job");
    }

    [TestMethod]
    public void ARefusalHoldsUntilTheNextAnswer()
    {
        var answers = Observed();
        _ = answers.Press(Cargo, ResizeAnswer.More);

        var spoken = answers.Finished(Cargo, AnswerResult.Refused("no room"));

        Assert.IsNull(spoken, "the card announces a refusal");
        Assert.AreEqual(new AnswerView(AnswerPhase.Failed, "no room"), answers.Views[Cargo]);
        Assert.IsFalse(answers.IsSending(Cargo));
        Assert.IsTrue(answers.Press(Cargo, ResizeAnswer.Keep));
        Assert.AreEqual(AnswerPhase.Sending, answers.Views[Cargo].Phase);
    }

    [TestMethod]
    [DataRow(ResizeAnswer.Keep, "cargo.exe kept at 6 cores and 2 GB of RAM")]
    [DataRow(ResizeAnswer.Pin, "cargo.exe pinned to 6 cores and 2 GB of RAM")]
    [DataRow(ResizeAnswer.More, "cargo.exe grew to 6 cores and 2 GB of RAM")]
    public void AnAnswerThatGoesThroughLeavesNoStateAndIsAnnounced(
        ResizeAnswer answer,
        string announcement)
    {
        var answers = Observed();
        _ = answers.Press(Cargo, answer);

        var spoken = answers.Finished(Cargo, new AnswerResult(true, "", 6, 2048));

        Assert.AreEqual(announcement, spoken);
        Assert.IsEmpty(answers.Views);
    }

    [TestMethod]
    public void AnAnswerForAJobThatLeftIsDropped()
    {
        var answers = Observed();
        _ = answers.Press(Cargo, ResizeAnswer.Keep);

        answers.Observe(Handoff.State(run: ["py"]));

        Assert.IsEmpty(answers.Views);
        Assert.IsNull(answers.Finished(Cargo, new AnswerResult(true, "", 6)));
    }

    [TestMethod]
    public void ARefusalIsDroppedWhenTheJobLeaves()
    {
        var answers = Observed();
        _ = answers.Press(Cargo, ResizeAnswer.Keep);
        _ = answers.Finished(Cargo, AnswerResult.Refused("no room"));

        answers.Observe(Handoff.State(run: ["py"]));

        Assert.IsEmpty(answers.Views);
    }

    private static UiState Resized(Lease lease)
    {
        var state = Handoff.State(run: ["cargo"]);
        return state with { Active = [state.Active[0] with { Lease = lease }] };
    }

    // The sample cargo lease after allotd lowered it from 8 to 3.5 cores two minutes ago.
    private static Lease Lowered(
        ResizeCause cause = ResizeCause.MeasuredBelow,
        float from = 8,
        float to = 3.5f,
        float? measured = 2.6f,
        ResizeHold? hold = null)
    {
        var state = Handoff.State(run: ["cargo"]);
        var lease = state.Active[0].Lease;
        return lease with
        {
            Profile = lease.Profile with { Cores = to },
            AskedCores = 8,
            MinCores = 4,
            ResizeHold = hold,
            Resizes =
            [
                new LeaseResize
                {
                    AtMs = Handoff.NowMs - 120_000,
                    Cause = cause,
                    FromCores = from,
                    ToCores = to,
                    MeasuredCores = measured,
                },
            ],
        };
    }

    // `lease` holding `to` MB of RAM, which its last resize also changed from `from`.
    private static Lease WithRam(Lease lease, ulong from, ulong to, ulong? peak) =>
        lease with
        {
            Profile = lease.Profile with { RamMb = to },
            Resizes =
            [
                lease.Resizes[^1] with { FromRamMb = from, ToRamMb = to, MeasuredRamMb = peak },
            ],
        };

    private static Dictionary<long, AnswerView> Answers(AnswerView view) =>
        new() { [Cargo] = view };

    private static JobItem Item(UiState state) =>
        FlyoutSnapshot.From(ServiceStatus.Running, state)
            .Groups.SelectMany(group => group.Jobs)
            .Single();

    private static JobCard CardOf(
        UiState state,
        IReadOnlyDictionary<long, StopView>? stops = null,
        IReadOnlyDictionary<long, AnswerView>? answers = null) =>
        FlyoutSnapshot.From(ServiceStatus.Running, state, stops, answers: answers)
            .Groups.SelectMany(group => group.Jobs)
            .Single()
            .Card;

    private static JobAnswers Observed()
    {
        var answers = new JobAnswers();
        answers.Observe(Resized(Lowered()));
        return answers;
    }
}
