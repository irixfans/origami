using System.Text.Json;

namespace Origami.Logic;

public enum PointerMode { Follow, Capture }

public sealed class AppSettings
{
    public string LibraryRoot { get; set; } = "";
    public PointerMode DefaultPointerMode { get; set; } = PointerMode.Follow;
    /// <summary>Per machine override, by machine key.</summary>
    public Dictionary<string, PointerMode> PointerModeByMachine { get; set; } = new();
    public bool ConfirmQuitWithRunningMachines { get; set; } = true;
    public Dictionary<string, bool> ConsolePanelByMachine { get; set; } = new();
    public Dictionary<string, double> ConsolePanelHeightByMachine { get; set; } = new();
    public const double DefaultPanelHeight = 220;
    /// <summary>The core's text for the library window's selection and the machine windows, kept between launches.</summary>
    public string WorkspaceState { get; set; } = "";

    public static string DefaultLibraryRoot() =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Origami", "Machines");

    /// <summary>Keep what was chosen for a machine when a rename gives it a new key.</summary>
    public void Renamed(string old, string now)
    {
        static void Move<T>(Dictionary<string, T> map, string from, string to)
        {
            if (map.Remove(from, out var value)) map[to] = value;
        }
        Move(PointerModeByMachine, old, now);
        Move(ConsolePanelByMachine, old, now);
        Move(ConsolePanelHeightByMachine, old, now);
    }

    public bool PanelFor(string key) => ConsolePanelByMachine.TryGetValue(key, out var on) && on;

    public double PanelHeightFor(string key) =>
        ConsolePanelHeightByMachine.TryGetValue(key, out var h) && h > 0 ? h : DefaultPanelHeight;

    /// <summary>The person's choice for the machine, else its own start, else the default. A machine that uses the person's own pointer can only follow it.</summary>
    public PointerMode ModeFor(string key, bool captureFirst = false, bool ownPointer = false) =>
        ownPointer ? PointerMode.Follow : PointerModeByMachine.TryGetValue(key, out var m) ? m : captureFirst ? PointerMode.Capture : DefaultPointerMode;
}

public sealed class SettingsStore
{
    readonly string _path;
    static readonly JsonSerializerOptions Opts = new() { WriteIndented = true };

    public SettingsStore(string path) { _path = path; }

    public static string DefaultPath() =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Origami", "settings.json");

    public AppSettings Load()
    {
        try
        {
            return JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(_path)) ?? new AppSettings();
        }
        catch (Exception e) when (e is IOException or JsonException or UnauthorizedAccessException)
        {
            // A missing or damaged file is a first run; the next Save replaces it.
            return new AppSettings();
        }
    }

    public void Save(AppSettings s)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
        var tmp = _path + ".tmp";
        File.WriteAllText(tmp, JsonSerializer.Serialize(s, Opts));
        File.Move(tmp, _path, overwrite: true);
    }
}
