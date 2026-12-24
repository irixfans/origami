using uniffi.origami_ffi;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Origami.Logic;

namespace Origami.App;

/// <summary>One screen of a machine that has several, in a window of its own. Closing it closes only the view.</summary>
public sealed class MonitorWindow : Window
{
    readonly ICoreClient _core;
    readonly string _key;
    readonly MonitorInfo _monitor;
    readonly List<CommandInfo> _commands;
    bool _sized, _closed;

    public DisplayView View { get; } = new();
    public int Head => _monitor.Head;
    /// <summary>Runs a command that is the machine's, not this window's.</summary>
    public Action<string>? Command { get; set; }

    public MonitorWindow(ICoreClient core, string key, MonitorInfo monitor)
    {
        _core = core; _key = key; _monitor = monitor;
        _commands = core.Commands().Where(c => c.Id is "machine.screenshot" or "machine.capture-mouse" || c.Id.StartsWith("view.scale-") || c.Id is "view.actual-size" or "view.fit").ToList();
        Title = monitor.Title;
        AppIcon.Apply(this);
        View.WindowHandle = () => WinRT.Interop.WindowNative.GetWindowHandle(this);
        View.Shortcut = OnShortcut;
        View.PointerModeChanged = () => Title = View.Captured ? $"{monitor.Title} ({OrigamiFfiMethods.OrigamiCaptureHint(OrigamiPlatform.Windows)})" : monitor.Title;
        Content = View;
        // The picture's child window is placed over the laid out pane, so it waits for one.
        View.Loaded += (_, _) => DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, Attach);
        Activated += (_, a) => { if (a.WindowActivationState == WindowActivationState.Deactivated) View.LoseFocus(); else View.FocusDisplay(); };
        AppWindow.Closing += (_, _) => { _closed = true; View.Hide(); View.DestroyWindow(); };
    }

    void Attach()
    {
        if (_closed || !View.IsLoaded || !View.Attach(_core, _key, Head) || _sized) return;
        _sized = true;
        SizeForPicture(null);
        View.FocusDisplay();
    }

    /// <summary>Follows the machine: its pointer mode, and its picture if it had none when the window opened.</summary>
    public void Sync(PointerMode mode)
    {
        View.Mode = mode;
        if (!View.Attached) Attach();
    }

    /// <summary>The view goes before the window it draws into.</summary>
    public void CloseView()
    {
        if (_closed) return;
        _closed = true;
        View.Hide();
        View.DestroyWindow();
        Close();
    }

    /// <summary>Sizes the window for a picture of <paramref name="dipsPerGuest"/> DIPs per guest pixel, or as the machine's own window first is.</summary>
    void SizeForPicture(double? dipsPerGuest)
    {
        if (View.HeadWidth <= 0 || AppWindow.Presenter is not OverlappedPresenter { State: OverlappedPresenterState.Restored }) return;
        var (r, wa) = (AppWindow.Position, DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea);
        var window = new PixelRect(r.X, r.Y, AppWindow.Size.Width, AppWindow.Size.Height);
        var work = new PixelRect(wa.X, wa.Y, wa.Width, wa.Height);
        var (pw, ph) = View.PaneSize;
        var k = dipsPerGuest ?? ViewScale.FirstScale(window, work, View.DeviceScale, pw, ph, View.HeadWidth, View.HeadHeight);
        var to = ViewScale.WindowFor(window, work, View.DeviceScale, pw, ph, View.HeadWidth, View.HeadHeight, 320, 240, k);
        AppWindow.MoveAndResize(new Windows.Graphics.RectInt32(to.X, to.Y, to.W, to.H));
    }

    /// <summary>The shortcuts that have a meaning for one picture; every other key is the guest's.</summary>
    bool OnShortcut(int vk, bool ctrl, bool shift, bool alt)
    {
        foreach (var c in _commands)
        {
            if (!Accelerator.TryParse(c.WindowsAccelerator, out var a) || !a.TakenOverGuest) continue;
            if (a.VirtualKey != vk || a.Ctrl != ctrl || a.Shift != shift || a.Alt != alt) continue;
            switch (c.Id)
            {
                case "view.scale-1x": SizeForPicture(1); break;
                case "view.scale-2x": SizeForPicture(2); break;
                case "view.actual-size": SizeForPicture(1 / View.DeviceScale); break;
                case "view.fit": break; // it always does
                default: Command?.Invoke(c.Id); break;
            }
            return true;
        }
        return false;
    }
}
