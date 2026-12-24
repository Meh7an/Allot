using System.Text.Json;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Links;

namespace Allot.Tray.Core.Tests;

// The cases are contract/text-fixtures/job-links.json, which the GNOME, KDE and macOS tests run
// too. A window case applies here when its expect has a "windows" key: the index of the window
// to bring forward, or null.
[TestClass]
public sealed class JobLinksTests
{
    [TestMethod]
    public void FolderNamesAreTheLastSegmentOfThePath()
    {
        foreach (var entry in Cases("folder_names"))
        {
            Assert.AreEqual(
                entry.GetProperty("name").GetString(),
                WindowPick.FolderName(entry.GetProperty("path").GetString()));
        }
    }

    [TestMethod]
    public void TitlesNameTheFolderOnlyAsAWholeSegment()
    {
        foreach (var entry in Cases("titles"))
        {
            var title = entry.GetProperty("title").GetString()!;
            Assert.AreEqual(
                entry.GetProperty("hit").GetBoolean(),
                WindowPick.TitleNames(title, entry.GetProperty("folder").GetString()!),
                title);
        }
    }

    [TestMethod]
    public void TheNearestWindowOwnerThenTheTitleThenTheMostRecentWindowIsPicked()
    {
        var ran = 0;
        foreach (var entry in Cases("windows"))
        {
            if (!entry.GetProperty("expect").TryGetProperty("windows", out var expected))
            {
                continue;
            }
            var windows = entry.GetProperty("windows").EnumerateArray().Select(Window).ToList();
            var pick = WindowPick.Pick(
                Chain(entry), windows, entry.GetProperty("folder").GetString());
            Assert.AreEqual(
                expected.ValueKind == JsonValueKind.Null ? null : expected.GetInt32(),
                pick,
                entry.GetProperty("name").GetString());
            ran++;
        }
        Assert.IsGreaterThan(0, ran);
    }

    [TestMethod]
    public void OnlyAnActiveJobWithALiveChainHasACommandLink()
    {
        foreach (var entry in Cases("links"))
        {
            var row = entry.GetProperty("row").GetString() switch
            {
                "active" => LinkRow.Active,
                "queued" => LinkRow.Queued,
                "recent" => LinkRow.Recent,
                var other => throw new InvalidDataException(other),
            };
            var expect = entry.GetProperty("expect");
            Assert.AreEqual(
                new JobLinks(
                    expect.GetProperty("command").GetBoolean(),
                    expect.GetProperty("folder").GetBoolean()),
                JobLinks.For(
                    row,
                    Chain(entry),
                    entry.GetProperty("cwd_openable").GetBoolean(),
                    entry.GetProperty("app_gone").GetBoolean()),
                entry.GetProperty("name").GetString());
        }
    }

    private static List<JsonElement> Cases(string name)
    {
        using var document = JsonDocument.Parse(
            File.ReadAllText(
                Path.Combine(AppContext.BaseDirectory, "TextFixtures", "job-links.json")));
        return document.RootElement.GetProperty(name).EnumerateArray()
            .Select(entry => entry.Clone())
            .ToList();
    }

    private static List<HostProcess> Chain(JsonElement entry) =>
        entry.GetProperty("chain").EnumerateArray()
            .Select(process => process.Deserialize(ContractJsonContext.Default.HostProcess)!)
            .ToList();

    private static HostWindow Window(JsonElement window)
    {
        var traits = WindowTraits.None;
        if (window.TryGetProperty("flags", out var names))
        {
            foreach (var name in names.EnumerateArray())
            {
                traits |= name.GetString() switch
                {
                    "hidden" => WindowTraits.Hidden,
                    "owned" => WindowTraits.Owned,
                    "tool" => WindowTraits.Tool,
                    "no_activate" => WindowTraits.NoActivate,
                    "cloaked" => WindowTraits.Cloaked,
                    var other => throw new InvalidDataException(other),
                };
            }
        }
        return new HostWindow(
            window.GetProperty("pid").GetUInt32(),
            window.GetProperty("title").GetString()!,
            traits);
    }
}
