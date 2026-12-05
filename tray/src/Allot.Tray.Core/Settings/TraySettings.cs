using System.Text.Json;
using System.Text.Json.Serialization;

namespace Allot.Tray.Core.Settings;

// Every member is { get; set; } with its default: the System.Text.Json source generator sets
// init-only members in its object initializer even when the JSON lacks them, which would turn a
// missing toggle into false instead of its default.

/// <summary>
/// What the tray app remembers in <c>tray.json</c>. Launch at logon is not here: it lives in the
/// autostart entry itself.
/// </summary>
public sealed record TraySettings
{
    public MeterToggles Meters { get; set; } = new();

    public NotificationToggles Notifications { get; set; } = new();

    /// <summary>
    /// Whether the Resources card shows its meter rows; collapsed shows the summary line.
    /// </summary>
    public bool ResourcesExpanded { get; set; }

    /// <summary>
    /// The first-run card was dismissed with Done.
    /// </summary>
    public bool FirstRunDone { get; set; }

    /// <summary>
    /// The first-run card has shown once: the flyout opened by itself and Launch at logon was
    /// turned on, which neither does again.
    /// </summary>
    public bool FirstRunShown { get; set; }

    /// <summary>
    /// Where the Settings window was last, or <c>null</c> before it was first moved.
    /// </summary>
    public WindowPlacement? SettingsWindow { get; set; }
}

/// <summary>
/// A window's restored rect: the top-left corner in physical pixels (screen coordinates) and the
/// size in DIPs, so a restore onto a monitor with another scale keeps its size on screen. It stays
/// the restored rect while the window is maximized.
/// </summary>
public sealed record WindowPlacement
{
    public int X { get; set; }

    public int Y { get; set; }

    public double WidthDip { get; set; }

    public double HeightDip { get; set; }

    public bool Maximized { get; set; }
}

/// <summary>
/// The ⋯ › Meters check items; all on by default.
/// </summary>
public sealed record MeterToggles
{
    public bool Cpu { get; set; } = true;

    public bool Ram { get; set; } = true;

    public bool Gpu { get; set; } = true;

    public bool Vram { get; set; } = true;

    public bool Drives { get; set; } = true;

    /// <summary>
    /// Read and write rates on the drive rows; disabled in the menu while Drives is off.
    /// </summary>
    public bool DriveActivity { get; set; } = true;
}

/// <summary>
/// The ⋯ › Notifications check items.
/// </summary>
public sealed record NotificationToggles
{
    public bool ServiceStopped { get; set; } = true;

    public bool RunningLong { get; set; } = true;

    public bool BenchmarkFinished { get; set; } = true;

    public bool JobFinished { get; set; }

    public bool KilledOutsideFlyout { get; set; }

    public bool UpdateAvailable { get; set; } = true;

    /// <summary>
    /// A session keeps the machine busy with no lease; off by default, as the flyout's No lease
    /// line already shows it.
    /// </summary>
    public bool UnleasedLoad { get; set; }
}

[JsonSourceGenerationOptions(
    PropertyNamingPolicy = JsonKnownNamingPolicy.SnakeCaseLower,
    WriteIndented = true,
    IndentSize = 2,
    NewLine = "\n",
    ReadCommentHandling = JsonCommentHandling.Skip,
    AllowTrailingCommas = true,
    RespectNullableAnnotations = true)]
[JsonSerializable(typeof(TraySettings))]
internal sealed partial class SettingsJsonContext : JsonSerializerContext
{
}
