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

        Assert.AreEqual("Kept at 3.5 cores", card.Detail);
        Assert.AreEqual($"{Reservation}\nallotd no longer resizes this run", card.DetailTooltip);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void PinnedReadsPinnedAndSaysEveryRunReservesIt()
    {
        var card = CardOf(Resized(Lowered(hold: ResizeHold.Pinned)));

        Assert.AreEqual("Pinned at 3.5 cores", card.Detail);
        Assert.AreEqual(
            $"{Reservation}\nEvery run of this job reserves 3.5 cores",
            card.DetailTooltip);
        Assert.IsNull(card.Answers);
    }

    [TestMethod]
    public void HeldWithoutAResizeStillShows()
    {
        var card = CardOf(Resized(Lowered(hold: ResizeHold.Pinned) with { Resizes = [] }));

        Assert.AreEqual("Pinned at 3.5 cores", card.Detail);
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
                "Pin 8 cores",
                "Pin cargo.exe to 8 cores",
                "Every run of this job reserves 8 cores and is never lowered"),
            strip.Pin);
    }

    [TestMethod]
    public void MoreIsHiddenWhenTheJobHoldsTheAskedCores()
    {
        var strip = CardOf(Resized(Lowered() with { AskedCores = 3.5f })).Answers;

        Assert.IsNotNull(strip);
        Assert.IsNull(strip.More);
        Assert.AreEqual("Pin 3.5 cores", strip.Pin.Label);
        Assert.AreEqual("Keep cargo.exe at 8 cores", strip.Keep.Name);
    }

    [TestMethod]
    public void ALeaseWithoutAskedCoresAsksForWhatItHolds()
    {
        var strip = CardOf(Resized(Lowered() with { AskedCores = null })).Answers;

        Assert.IsNotNull(strip);
        Assert.IsNull(strip.More);
        Assert.AreEqual("Pin 3.5 cores", strip.Pin.Label);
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
        Assert.AreEqual("Pin 8 cores", row.PinLabel);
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
    [DataRow(ResizeAnswer.Keep, "cargo.exe kept at 6 cores")]
    [DataRow(ResizeAnswer.Pin, "cargo.exe pinned to 6 cores")]
    [DataRow(ResizeAnswer.More, "cargo.exe grew to 6 cores")]
    public void AnAnswerThatGoesThroughLeavesNoStateAndIsAnnounced(
        ResizeAnswer answer,
        string announcement)
    {
        var answers = Observed();
        _ = answers.Press(Cargo, answer);

        var spoken = answers.Finished(Cargo, new AnswerResult(true, "", 6));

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
