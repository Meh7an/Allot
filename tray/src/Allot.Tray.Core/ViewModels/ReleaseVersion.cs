using System.Globalization;

namespace Allot.Tray.Core.ViewModels;

/// <summary>
/// The version of a release, such as <c>0.7.0</c> or <c>0.7.0-beta.1</c>, ordered as semantic
/// versioning orders them: a pre-release comes before its release. Build metadata after <c>+</c>
/// is ignored.
/// </summary>
internal sealed class ReleaseVersion : IComparable<ReleaseVersion>
{
    private readonly Version _release;
    private readonly string[] _preRelease;

    private ReleaseVersion(Version release, string[] preRelease)
    {
        _release = release;
        _preRelease = preRelease;
    }

    /// <returns>The version, or <c>null</c> when <paramref name="text"/> is none.</returns>
    public static ReleaseVersion? Parse(string? text)
    {
        var parts = (text ?? "").Split('+')[0].Split('-', 2);
        return Version.TryParse(parts[0], out var release)
            ? new(release, parts.Length == 2 ? parts[1].Split('.') : [])
            : null;
    }

    public int CompareTo(ReleaseVersion? other)
    {
        if (other is null)
        {
            return 1;
        }

        var byRelease = _release.CompareTo(other._release);
        if (byRelease != 0)
        {
            return byRelease;
        }

        if (_preRelease.Length == 0 || other._preRelease.Length == 0)
        {
            return other._preRelease.Length.CompareTo(_preRelease.Length);
        }

        foreach (var (left, right) in _preRelease.Zip(other._preRelease))
        {
            var byPart = ComparePart(left, right);
            if (byPart != 0)
            {
                return byPart;
            }
        }

        return _preRelease.Length.CompareTo(other._preRelease.Length);
    }

    // Numbers compare as numbers and come before text.
    private static int ComparePart(string left, string right) => (Number(left), Number(right)) switch
    {
        ({ } one, { } two) => one.CompareTo(two),
        ({ }, null) => -1,
        (null, { }) => 1,
        _ => string.CompareOrdinal(left, right),
    };

    private static ulong? Number(string text) =>
        ulong.TryParse(text, NumberStyles.None, CultureInfo.InvariantCulture, out var number)
            ? number
            : null;
}
