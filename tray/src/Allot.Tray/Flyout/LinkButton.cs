using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;

namespace Allot.Tray.Flyout;

/// <summary>
/// A job card's link: a subtle button with the hand cursor. WinUI 3 has no cursor property on
/// Button, only the protected one this sets.
/// </summary>
public sealed partial class LinkButton : Button
{
    public LinkButton() =>
        ProtectedCursor = InputSystemCursor.Create(InputSystemCursorShape.Hand);
}
