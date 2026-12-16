using Allot.Tray.Core.Contract;

namespace Allot.Tray.Core.ServiceSettings;

/// <summary>
/// A pin's RAM, shown in MB or GB; <c>null</c> while the pin holds cores only, which an emptied
/// box brings back.
/// </summary>
public sealed class PinRamModel : NumberModel
{
    public PinRamModel(SettingSpec spec, IValueHost host, double? value)
        : base(spec, host, value, ValueUnit.Memory)
    {
        UseGigabytesWhileEmpty();
    }

    /// <inheritdoc/>
    public override void Commit(double shown)
    {
        // The number box reports an emptied box as not a number, and leaves out text it cannot
        // read.
        if (double.IsNaN(shown))
        {
            SetAutomatic(true);
        }
        else
        {
            base.Commit(shown);
        }
    }

    /// <inheritdoc/>
    protected override void Loaded()
    {
        base.Loaded();
        UseGigabytesWhileEmpty();
    }

    // An empty box would show MB, where a typed 4 pins 4 MB.
    private void UseGigabytesWhileEmpty()
    {
        if (Value is null)
        {
            Unit = ValueUnit.Memory[^1];
        }
    }
}
