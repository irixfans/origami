namespace Origami.Logic;

public enum MachineControl { Reset, PowerButton, Nmi, Pause, Resume }

public enum MachineState { Stopped, Starting, Running, Paused, Stopping, Exited, LeftRunning, NeedsUpgrade }

public sealed record MachineSummary(
    string Key,
    string Name,
    string Product,
    string ProductLabel,
    string? Topology,
    int Nodes,
    int MemoryPerNodeMiB,
    MachineState State,
    string? Problem,
    bool HasDisplay = true,
    bool NeedsUpgrade = false,
    /// <summary>What the system disk holds, such as "IRIX 6.5.30", once the core has read it.</summary>
    string? SystemDisk = null,
    /// <summary>Whether the machine runs IRIX: Install IRIX is only for those.</summary>
    bool RunsIrix = true,
    /// <summary>The tiles under the name, as the core words them.</summary>
    IReadOnlyList<SummaryCard>? Cards = null,
    /// <summary>Shown before upgrading when older Origami releases cannot open the result.</summary>
    string? UpgradeWarning = null,
    /// <summary>Whether a click captures the mouse until the person chooses otherwise.</summary>
    bool CaptureFirst = false,
    /// <summary>Whether the person's own pointer stays over the picture, with no capture; the core's own-pointer note says why.</summary>
    bool OwnPointer = false);

public sealed record SummaryCard(string Title, string Value);

/// <summary>Note is the core's reason when it says more than the state pill does.</summary>
public sealed record MachineStatus(MachineState State, string Reason, string? LastError, string? Note = null, string? DiskFull = null, bool HostAudioMuted = false, bool CanShutDown = false, bool ShutDownSlow = false, bool CanSendCtrlAltDel = false, string? StartHelp = null);

/// <summary>One head's picture as the core reports it. Seq moves when the picture does.</summary>
public sealed record DisplayInfo(bool Active, int Width, int Height, ulong Seq);

/// <summary>One screen of a machine that has several, in the core's words. The machine's own page shows the <paramref name="Shown"/> one.</summary>
public sealed record MonitorInfo(int Head, string Name, string Title, bool Shown);

public enum MachineEventKind { StateChanged, DisplayChanged, ConsoleOutput, OperationChanged, LibraryChanged }

public sealed record MachineEvent(string Key, MachineEventKind Kind);

public enum InputKind { Key, PointerMove, PointerAt, Button, Wheel }

/// <summary>One input event; a key's code is evdev, mapped to the core's key by <see cref="GuestKeys"/>.</summary>
public readonly record struct InputEvent(InputKind Kind, int A = 0, int B = 0, bool Down = false, int Head = 0)
{
    public static InputEvent Key(int evdev, bool down) => new(InputKind.Key, evdev, 0, down);
    public static InputEvent Move(int dx, int dy) => new(InputKind.PointerMove, dx, dy);
    public static InputEvent At(int x, int y, int head = 0) => new(InputKind.PointerAt, x, y, false, head);
    /// <summary>Button 0 left, 1 middle, 2 right.</summary>
    public static InputEvent Button(int b, bool down) => new(InputKind.Button, b, 0, down);
    public static InputEvent Wheel(int notches) => new(InputKind.Wheel, notches);
}
