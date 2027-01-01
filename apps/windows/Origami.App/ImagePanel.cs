using uniffi.origami_ffi;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Origami.Logic;

namespace Origami.App;

/// <summary>The one place a disk image, a package or a folder is chosen. The self-test queues answers because a native picker cannot be driven headless.</summary>
public static class PathPicker
{
    public static IntPtr Hwnd;
    public static readonly Queue<string> Answers = new();

    public static async Task<string?> PickFileAsync()
    {
        if (Answers.Count > 0) return Answers.Dequeue();
        var picker = new Windows.Storage.Pickers.FileOpenPicker();
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Hwnd);
        return (await picker.PickSingleFileAsync())?.Path;
    }

    /// <summary>A folder, from the same queue of self-test answers.</summary>
    public static async Task<string?> PickFolderAsync()
    {
        if (Answers.Count > 0) return Answers.Dequeue();
        var picker = new Windows.Storage.Pickers.FolderPicker();
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Hwnd);
        return (await picker.PickSingleFolderAsync())?.Path;
    }
}

/// <summary>The questions about one chosen image, as New Machine and Add Disk Image both ask them. A ContentDialog cannot open another, so Settings hosts this inline.</summary>
public sealed class ImagePanel
{
    public StackPanel Root { get; }
    public ImageChoice Choice { get; } = new();
    public event Action? Changed;
    readonly ICoreClient _core;
    readonly string? _machine;
    readonly Button _choose = new() { Content = Ui.T(OrigamiUiString.ChooseAnImage) };
    readonly TextBlock _file = new() { TextWrapping = TextWrapping.Wrap };
    readonly TextBlock _badge = new() { Opacity = 0.8 };
    readonly ComboBox _place = new() { Header = Ui.T(OrigamiUiString.WhereShouldTheDiskLive), SelectedIndex = 0, HorizontalAlignment = HorizontalAlignment.Stretch };
    readonly ComboBox _keep = new() { Header = Ui.T(OrigamiUiString.HowShouldChangesBeKept), SelectedIndex = 0, HorizontalAlignment = HorizontalAlignment.Stretch };
    readonly TextBlock _note = new() { TextWrapping = TextWrapping.Wrap };
    readonly TextBlock _windowsNote = new() { TextWrapping = TextWrapping.Wrap, Foreground = new Microsoft.UI.Xaml.Media.SolidColorBrush(Microsoft.UI.Colors.IndianRed) };
    readonly ComboBox _windows = new() { Header = Ui.T(OrigamiUiString.WhichWindowsIsOnThisDisk), SelectedIndex = -1, HorizontalAlignment = HorizontalAlignment.Stretch };
    string _product = "";
    ScsiAddress? _target;

    /// <param name="machineKey">The machine the image is for, once it exists.</param>
    public ImagePanel(ICoreClient core, string? machineKey)
    {
        _core = core;
        _machine = machineKey;
        AutomationProperties.SetAutomationId(_choose, "disk.choose");
        AutomationProperties.SetAutomationId(_file, "disk.file");
        AutomationProperties.SetAutomationId(_badge, "disk.badge");
        AutomationProperties.SetAutomationId(_place, "disk.place");
        AutomationProperties.SetAutomationId(_keep, "disk.keep");
        AutomationProperties.SetAutomationId(_note, "disk.note");
        AutomationProperties.SetAutomationId(_windows, "disk.windows");
        AutomationProperties.SetAutomationId(_windowsNote, "disk.windows-note");
        _windows.ItemsSource = new List<string> { Ui.T(OrigamiUiString.WindowsNt40), Ui.T(OrigamiUiString.Windows2000) };
        var labels = core.Labels();
        _place.ItemsSource = labels.Place.ToList();
        _place.SelectedIndex = 0;
        _keep.ItemsSource = labels.Keep.ToList();
        _keep.SelectedIndex = 0;
        var help = new TextBlock { Text = labels.SameKind, TextWrapping = TextWrapping.Wrap, Opacity = 0.7 };
        Root = new StackPanel { Spacing = 8, Children = { _choose, _file, _badge, _place, _keep, _windowsNote, _windows, _note, help } };
        _choose.Click += async (_, _) => await ChooseAsync();
        _place.SelectionChanged += (_, _) => { Choice.Copy = _place.SelectedIndex == 0; Sync(); };
        _keep.SelectionChanged += (_, _) => { Choice.Apart = _keep.SelectedIndex == 0; Sync(); };
        _windows.SelectionChanged += (_, _) =>
        {
            Choice.Windows = _windows.SelectedIndex switch { 0 => WindowsRelease.Nt40, 1 => WindowsRelease.Windows2000, _ => null };
            Sync();
        };
        Sync();
    }

    /// <summary>Ask about the image as the system disk of a new <paramref name="product"/>. True if that left the image behind.</summary>
    public bool SetProduct(string product)
    {
        bool Windows(string p) => _core.AskWindows(p, WindowsOnDisk.NotFound).Ask;
        // A Windows disk is no good to another machine, nor the other way round.
        var switched = _product.Length > 0 && Windows(_product) != Windows(product);
        _product = product;
        if (switched)
        {
            // A read still going finds another path and is dropped.
            Choice.Path = null; Choice.Check = null; Choice.Error = null;
            _windows.SelectedIndex = -1;
        }
        Sync();
        return switched;
    }

    /// <summary>Ask about the image as a disk that Settings adds to a <paramref name="product"/> at <paramref name="target"/>.</summary>
    public void SetPlace(string product, ScsiAddress target) { _target = target; SetProduct(product); }

    public async Task ChooseAsync()
    {
        if (await PathPicker.PickFileAsync() is { } path) await SetAsync(path);
    }

    public async Task SetAsync(string path)
    {
        Choice.Path = path; Choice.Check = null; Choice.Error = null; Choice.Badge = Ui.T(OrigamiUiString.Reading);
        _windows.SelectedIndex = -1; // the answer was about the last file
        Sync();
        try
        {
            var check = await _core.CheckDiskImageAsync(path, _machine);
            string? os;
            try { os = await _core.DiskOsAsync(path); } catch { os = null; }
            if (Choice.Path != path) return; // another file was chosen meanwhile
            Choice.Check = check; Choice.Badge = os ?? "";
        }
        // Caught even when stale, or it would leave the click handler and close the app.
        catch (Exception e) { if (Choice.Path == path) Choice.Error = e.Message; }
        Sync();
    }

    void Sync()
    {
        Choice.Verdict = Choice.Check is { } checkd ? _core.Verdict(checkd, Choice.Copy) : null;
        Choice.Question = Choice.Check is not { } found ? null : _target is { } at ? _core.AskWindowsAt(_product, found.Windows, at) : _core.AskWindows(_product, found.Windows);
        // The question can appear below what the dialog shows, and Create waits for it.
        var appeared = Choice.Question?.Ask == true && _windows.Visibility == Visibility.Collapsed;
        _windows.Visibility = Choice.Question?.Ask == true ? Visibility.Visible : Visibility.Collapsed;
        if (appeared) _windows.DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () => { _windows.UpdateLayout(); _windows.StartBringIntoView(); });
        _windowsNote.Text = Choice.Question?.Warning ?? "";
        _windowsNote.Visibility = Choice.Question?.Warning is null ? Visibility.Collapsed : Visibility.Visible;
        var shown = Choice.Path is not null;
        var read = Choice.Check is not null;
        _file.Visibility = shown ? Visibility.Visible : Visibility.Collapsed;
        _file.Text = shown ? System.IO.Path.GetFileName(Choice.Path!) + (read ? "  " + _core.SizeLabel(Choice.Check!.Bytes) : "") : "";
        _badge.Visibility = shown && Choice.Error is null && Choice.Badge.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        _badge.Text = Choice.Badge;
        _place.Visibility = read ? Visibility.Visible : Visibility.Collapsed;
        _keep.Visibility = read && Choice.Check!.IsChd ? Visibility.Visible : Visibility.Collapsed;
        var note = Choice.Error ?? Choice.Verdict?.Note;
        var bad = Choice.Error is not null || (Choice.Verdict?.Warning ?? false);
        if (note is not null)
        {
            _note.Text = note;
            _note.Opacity = bad ? 1 : 0.7;
            _note.Foreground = new Microsoft.UI.Xaml.Media.SolidColorBrush(bad ? Microsoft.UI.Colors.IndianRed : Microsoft.UI.Colors.Gray);
            _note.Visibility = Visibility.Visible;
        }
        else _note.Visibility = Visibility.Collapsed;
        Changed?.Invoke();
    }
}
