using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using System.Text.Json.Serialization.Metadata;

using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.Tests;

[TestClass]
public sealed class ContractFixtureTests
{
    private static readonly string FixtureDirectory =
        Path.Combine(AppContext.BaseDirectory, "Fixtures");

    // Production ignores unknown members, as serde does; in a fixture one would mean the
    // generated types miss a field.
    private static readonly JsonSerializerOptions NoUnknownMembers =
        new(ContractJsonContext.Default.Options)
        {
            UnmappedMemberHandling = JsonUnmappedMemberHandling.Disallow,
        };

    // Every fixture file names its root type by its prefix.
    private static readonly IReadOnlyDictionary<string, Type> FixtureRoots =
        new Dictionary<string, Type>(StringComparer.Ordinal)
        {
            ["ui-state-"] = typeof(UiState),
            ["kill-response-"] = typeof(KillResponse),
            ["remove-response"] = typeof(RemoveResponse),
            ["answer-request"] = typeof(AnswerRequest),
            ["answer-response-"] = typeof(AnswerResponse),
            ["settings-spec"] = typeof(SettingsSpec),
            ["stop-record"] = typeof(StopRecord),
            ["settings-state"] = typeof(SettingsState),
            ["settings-refusal-"] = typeof(SettingsRefusal),
            ["fit-preview"] = typeof(FitPreview),
            ["command-test"] = typeof(CommandTest),
            ["settings-patch"] = typeof(SettingsPatch),
            ["classify-request"] = typeof(ClassifyRequest),
            ["shutdown-request"] = typeof(ShutdownRequest),
            ["announce-request"] = typeof(AnnounceRequest),
        };

    public static IEnumerable<object[]> FixtureFiles =>
        Directory.GetFiles(FixtureDirectory, "*.json")
            .Order(StringComparer.Ordinal)
            .Select(path => new object[] { Path.GetFileName(path) });

    [TestMethod]
    [DynamicData(nameof(FixtureFiles))]
    public void EveryFixtureDecodesWithoutUnknownMembers(string fileName)
    {
        var json = File.ReadAllText(Path.Combine(FixtureDirectory, fileName));
        var root = FixtureRoots.Single(
            pair => fileName.StartsWith(pair.Key, StringComparison.Ordinal));

        var decoded = JsonSerializer.Deserialize(json, NoUnknownMembers.GetTypeInfo(root.Value));

        Assert.IsInstanceOfType(decoded, root.Value);
    }

    [TestMethod]
    public void KillFixturesKeepTheTreeAndTheUntouchedReason()
    {
        var tree = DecodeResponse("kill-response-tree", ContractJsonContext.Default.KillResponse);
        var untouched = DecodeResponse(
            "kill-response-untouched", ContractJsonContext.Default.KillResponse);

        Assert.AreEqual(EndCause.Killed, tree.Lease.EndCause);
        Assert.AreEqual(LeaseState.Expired, tree.Lease.State);
        Assert.AreEqual(31_020U, tree.Lease.Bindings[0].Root?.Pid);
        Assert.HasCount(4, tree.Terminated);
        Assert.AreEqual("link.exe", tree.Failed[0].Name);
        Assert.AreEqual("protected", tree.Spared[0].Reason);
        Assert.IsNull(tree.UntouchedReason);
        Assert.IsEmpty(untouched.Terminated);
        Assert.IsEmpty(untouched.Lease.Bindings);
        Assert.IsNotNull(untouched.UntouchedReason);
    }

    [TestMethod]
    public void RemoveFixtureEndsTheQueuedLease()
    {
        var removed = DecodeResponse("remove-response", ContractJsonContext.Default.RemoveResponse);

        Assert.AreEqual(EndCause.Removed, removed.Lease.EndCause);
        Assert.IsNull(removed.Lease.GrantedAtMs);
        Assert.IsNotNull(removed.Lease.EndedAtMs);
    }

    [TestMethod]
    public void BusyFixtureKeepsJobsQueueAndNotice()
    {
        var state = DecodeFixture("busy");

        Assert.HasCount(2, state.Active);
        Assert.AreEqual(JobClass.GpuHeavy, state.Active[0].Lease.Class);
        Assert.IsFalse(state.Active[0].Process?.Bound);
        Assert.IsNull(state.Active[0].Process?.Exe);
        Assert.IsTrue(state.Active[1].Process?.Bound);
        Assert.AreEqual(LeaseState.Active, state.Active[1].Lease.State);
        Assert.IsNull(state.Active[1].Lease.EndCause);
        Assert.IsEmpty(state.Active[1].Lease.Bindings);
        Assert.AreEqual(120UL, state.Queue[0].Verdict.WaitEstimateSecs);
        Assert.IsNull(state.Queue[1].Verdict.WaitEstimateSecs);
        Assert.IsNull(state.Queue[1].Lease.Class);
        Assert.IsNull(state.Sessions[2].Cwd);
        Assert.AreEqual(EndCause.Killed, state.Notices[0].Cause);
        Assert.IsNull(state.Notices[0].DeliveredAtMs);
    }

    [TestMethod]
    public void BenchmarkFixtureDecodesItsPhase()
    {
        var state = DecodeFixture("benchmark");

        Assert.AreEqual(LeaseKind.BenchmarkExclusive, state.Queue[0].Lease.Kind);
        var measuring = state.Queue[0].Verdict.Benchmark as BenchmarkProgress.Measuring;
        Assert.IsNotNull(measuring);
        Assert.AreEqual(6UL, measuring.MeasuredSecs);
        Assert.AreEqual(10UL, measuring.NeededSecs);
        Assert.IsNull(state.Queue[1].Verdict.Benchmark);
        Assert.HasCount(2, state.Meters.Gpus);
        Assert.IsNull(state.Meters.Gpus[1].VramTotalMb);
    }

    [TestMethod]
    public void IdleFixtureKeepsRunsFromBeforeSessionsAndCauses()
    {
        var state = DecodeFixture("idle");

        Assert.IsEmpty(state.Active);
        Assert.AreEqual(EndCause.Killed, state.Recent[1].EndCause);
        Assert.IsFalse(state.Recent[2].Noise?.QuietAtStart);
        Assert.IsNull(state.Recent[3].LeaseId);
        Assert.IsNull(state.Recent[3].Session);
        Assert.IsNull(state.Recent[3].EndCause);
        Assert.IsNotNull(state.Notices[0].DeliveredAtMs);
        Assert.AreEqual(12u, state.Recent[0].Stats?.Runs);
        Assert.AreEqual(3.0f, state.Recent[0].Stats?.P90.Cores);
        Assert.IsNull(state.Recent[2].Stats);
    }

    [TestMethod]
    public void FirstRunFixtureHasNoFirstSession()
    {
        var state = DecodeFixture("first-run");

        Assert.IsNull(state.FirstSessionAtMs);
        Assert.IsEmpty(state.Sessions);
        Assert.IsEmpty(state.Meters.Gpus);
        Assert.IsEmpty(state.Meters.Drives);
    }

    [TestMethod]
    public void WindowsFixtureLeavesTheCrossPlatformFieldsAtTheirDefaults()
    {
        var state = DecodeFixture("busy");

        Assert.IsNull(state.Active[0].Lease.Isolation);
        Assert.IsFalse(state.Meters.Gpus[0].UnifiedMemory);
        Assert.AreEqual(Accuracy.Exact, state.Meters.Gpus[0].ProcessLoad);
    }

    [TestMethod]
    public void LinuxFixtureKeepsIsolationAndMountPoints()
    {
        var state = DecodeFixture("linux");

        var tree = state.Active[0].Lease.Isolation;
        Assert.IsNotNull(tree);
        Assert.AreEqual(IsolationKind.Tree, tree.Kind);
        Assert.IsNull(tree.Scope);
        Assert.IsNull(tree.Limits.CpuCores);
        var cgroup = state.Active[1].Lease.Isolation;
        Assert.IsNotNull(cgroup);
        Assert.AreEqual(IsolationKind.Cgroup, cgroup.Kind);
        Assert.AreEqual("allot-lease-61.scope", cgroup.Scope);
        Assert.AreEqual(8.0f, cgroup.Limits.CpuCores);
        Assert.AreEqual(4096UL, cgroup.Limits.MemoryHighMb);
        Assert.IsNull(cgroup.Limits.MemoryMaxMb);
        Assert.IsNull(state.Queue[0].Lease.Isolation);
        Assert.AreEqual("/home", state.Meters.Drives[1].Name);
    }

    [TestMethod]
    public void MacosFixtureSharesMemoryAndEstimatesGpuLoad()
    {
        var state = DecodeFixture("macos");

        var gpu = state.Meters.Gpus[0];
        Assert.IsTrue(gpu.UnifiedMemory);
        Assert.AreEqual(Accuracy.Estimated, gpu.ProcessLoad);
        Assert.IsNull(gpu.VramTotalMb);
        Assert.AreEqual(8_192UL, gpu.ReservedVramMb);
        Assert.AreEqual(IsolationKind.Tree, state.Active[0].Lease.Isolation?.Kind);
    }

    [TestMethod]
    public void MissingLeaseCwdDecodesAsEmpty()
    {
        var root = FixtureNode("busy");
        root["active"]![0]!["lease"]!.AsObject().Remove("cwd");

        var state = Decode(root.ToJsonString(), ContractJsonContext.Default.UiState);

        Assert.AreEqual("", state.Active[0].Lease.Cwd);
    }

    [TestMethod]
    public void BenchmarkPhaseMayFollowItsFields()
    {
        var root = FixtureNode("benchmark");
        var benchmark = root["queue"]![0]!["verdict"]!["benchmark"]!.AsObject();
        var phase = benchmark["phase"]!.GetValue<string>();
        benchmark.Remove("phase");
        benchmark["phase"] = phase;

        var state = Decode(root.ToJsonString(), ContractJsonContext.Default.UiState);

        Assert.IsInstanceOfType<BenchmarkProgress.Measuring>(state.Queue[0].Verdict.Benchmark);
    }

    [TestMethod]
    public void MissingRequiredMemberIsRejected()
    {
        var root = FixtureNode("busy");
        root.Remove("generated_at_ms");

        AssertRejected(root);
    }

    [TestMethod]
    public void NullRequiredStringIsRejected()
    {
        var root = FixtureNode("busy");
        root["service"]!["version"] = null;

        AssertRejected(root);
    }

    [TestMethod]
    public void UnknownEnumNameIsRejected()
    {
        var root = FixtureNode("busy");
        root["active"]![0]!["lease"]!["state"] = "paused";

        AssertRejected(root);
    }

    [TestMethod]
    public void NumericEnumValueIsRejected()
    {
        var root = FixtureNode("busy");
        root["active"]![0]!["lease"]!["state"] = 1;

        AssertRejected(root);
    }

    [TestMethod]
    public void UnknownBenchmarkPhaseIsRejected()
    {
        var root = FixtureNode("benchmark");
        root["queue"]![0]!["verdict"]!["benchmark"]!["phase"] = "warming";

        AssertRejected(root);
    }

    [TestMethod]
    public void SettingsSpecFixtureDecodesEveryControlKind()
    {
        var spec = DecodeResponse("settings-spec", ContractJsonContext.Default.SettingsSpec);
        var settings = spec.Pages
            .SelectMany(page => page.Groups)
            .SelectMany(group => group.Settings)
            .ToDictionary(setting => setting.Key, StringComparer.Ordinal);

        var headroom = (SettingControl.Number)settings["admission.headroom_pct"].Control;
        Assert.AreEqual(Quantity.Percent, headroom.Quantity);
        Assert.AreEqual(15.0, headroom.Default);
        Assert.IsTrue(headroom.Max?.Exclusive);
        var idle = (SettingControl.Number)settings["leases.idle_release_secs"].Control;
        Assert.AreEqual(0.0, idle.Off?.Value);
        Assert.IsTrue(((SettingControl.Switch)settings["estimates.lower"].Control).Default);
        Assert.AreEqual("estimates.lower", settings["estimates.min_runs"].Requires?.Key);
        var classes = (SettingControl.SizeTable)settings["classes"].Control;
        Assert.HasCount(4, classes.Rows);
        Assert.IsNull(classes.NewRowName);
        var presets = (SettingControl.SizeTable)settings["presets"].Control;
        Assert.IsNotNull(presets.NewRowName);
        var rules = (SettingControl.RuleList)settings["classifier.rules"].Control;
        Assert.AreEqual(JobClass.CpuHeavy, rules.Default[0].Class);
        Assert.IsInstanceOfType<SettingControl.Choice>(rules.Fields[2].Control);
        Assert.IsInstanceOfType<SettingControl.StringList>(
            settings["classifier.light_flags"].Control);
        Assert.IsTrue(settings["daemon.port"].NeedsRestart);
        CollectionAssert.AreEqual(
            new[] { Platform.Linux }, settings["linux.scopes"].Platforms.ToArray());
    }

    [TestMethod]
    public void StopRecordFixtureNamesThePanel()
    {
        var record = DecodeResponse("stop-record", ContractJsonContext.Default.StopRecord);

        Assert.AreEqual(StoppedBy.Panel, record.By);
        Assert.AreEqual(1_792_824_120_000L, record.StoppedAtMs);
    }

    private static string ReadFixture(string scenario) =>
        File.ReadAllText(Path.Combine(FixtureDirectory, $"ui-state-{scenario}.json"));

    private static JsonObject FixtureNode(string scenario) =>
        JsonNode.Parse(ReadFixture(scenario))!.AsObject();

    private static UiState DecodeFixture(string scenario) =>
        Decode(ReadFixture(scenario), ContractJsonContext.Default.UiState);

    private static T DecodeResponse<T>(string fixture, JsonTypeInfo<T> typeInfo)
        where T : class =>
        Decode(File.ReadAllText(Path.Combine(FixtureDirectory, $"{fixture}.json")), typeInfo);

    private static T Decode<T>(string json, JsonTypeInfo<T> typeInfo)
        where T : class
    {
        var decoded = JsonSerializer.Deserialize(json, typeInfo);
        Assert.IsNotNull(decoded);
        return decoded;
    }

    private static void AssertRejected(JsonObject root) =>
        Assert.ThrowsExactly<JsonException>(
            () => JsonSerializer.Deserialize(
                root.ToJsonString(), ContractJsonContext.Default.UiState));
}
