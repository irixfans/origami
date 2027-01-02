# The Origami app

[Back to the README](../README.md)

Origami has a desktop app for Linux, macOS (Apple silicon and Intel) and Windows,
and an [Android app](#android) for phones and tablets. It
keeps a library of machines, starts them, shows their screens and serial
consoles, and edits their settings. It runs the same machines as the
[`origami` command](usage.md) and uses the same machine directories, so you can
create a machine in one and run it from the other.

New here? Go to [Create a machine](#create-a-machine), then [Start it](#start-it).

| Linux | macOS | Windows |
|---|---|---|
| ![Linux](images/app/linux-running.png) | ![macOS](images/app/macos-library.png) | ![Windows](images/app/windows-running.png) |

The walkthrough below shows the Linux app. macOS and Windows have the same
windows with their own look and shortcuts. Android has its own section at the end.

This guide follows one session: create a machine, pick an engine, start it,
use the console, pause it, take a screenshot, and look at Diagnostics, the CPU
panel, Settings, the Install IRIX assistant and About.

## Get the app

Minimum versions are macOS 15, Windows 10 version 1809, and Android 11. The
Android app also needs a 64-bit Arm processor and Vulkan 1.1. On macOS,
install with [Homebrew](https://brew.sh):
`brew install --cask irixfans/origami/origami`.

On Windows, run `origami-<version>-windows-x86_64-setup.exe` or
`origami-<version>-windows-arm64-setup.exe` from the
[release page](https://github.com/irixfans/origami/releases). It installs
for you alone under `%LocalAppData%\Programs\Origami` without asking for
administrator rights (the first page offers all users), adds Origami to the
Start menu and the `origami` command to PATH (untick the box to skip that),
and replaces an older install in place. Open a new terminal to use `origami`.
Uninstall it from Settings, Apps. Your machine library is never touched.

On Linux and macOS, or on Windows if you would rather not install, pick the
app archive for your computer from the same page:
`origami-<version>-linux-x86_64.tar.gz`, `origami-<version>-linux-arm64.tar.gz`,
`origami-<version>-macos-universal.zip` (one download for Apple silicon and
Intel Macs), `origami-<version>-windows-x86_64.zip` or
`origami-<version>-windows-arm64.zip`. The app archive includes
the `origami` command, so you do not need the `origami-cli-` archive beside
it. Extract it and keep the extracted files together. On Linux, open a terminal
in the extracted folder and run `./bin/origami-gtk`. On macOS, open
`Origami.app`; on Windows, the executable in the `app` folder.
The first time a machine needs
firmware, the app downloads and checks it, as `origami create` does.
The Linux app opens on Ubuntu 24.04, on x86-64 and arm64; install the
`librsvg2-common` package, or some icons are broken.

On Android, install `origami-<version>-android-arm64.apk` from the same page.
See [Android](#android).

Releases are signed: the Mac app is signed and notarized, and the Windows
installer, app and command are signed. The Android APK is signed with the release
key, SHA-256 `2C:35:B7:F6:C8:20:7B:B9:E7:C8:01:58:66:7D:64:9F:CE:54:85:19:23:D1:B4:64:C2:27:71:36:A8:CA:F6:73`.
`apksigner verify --print-certs` shows it in lowercase without colons, and an APK
signed by another key cannot update the installed app.

The Mac, Windows and Android downloads are signed, so there is nothing more to do.
Only if you built Origami yourself, or got it from a fork: on macOS run
`xattr -dr com.apple.quarantine Origami.app` once; on Windows choose More info,
then Run anyway.

The library is a folder of machine directories. The app starts with:

| Platform | Library folder |
|---|---|
| Linux | `~/.local/share/origami/machines` |
| macOS | `~/Library/Application Support/Origami/Machines` |
| Windows | `%LocalAppData%\Origami\Machines` |

Machines you made with `origami create` appear once their directory is in that
folder. On Linux, `origami-gtk --library DIR` opens another folder. On macOS
and Windows use `--machines DIR` and `--library DIR` respectively.

## The window

![The Origami window with one stopped machine](images/app/linux-library.png)

The Machines list is on the left, one row per machine: its name over its model,
or over its state as a dot and a word when it is not stopped. Selecting a row
shows the machine on the right: its picture and a Start button, with cards
below for its Memory, its Model, the System on its disk when Origami recognises
one (such as IRIX 6.5.30), and its Nodes on a machine that has several. The
machine's name and state head the window, and the state is shown there and in
its row, and nowhere else. A click or an arrow key on a row selects it and
shows the machine at once. The machine you leave keeps running, with its
console and scrollback. Ctrl+Shift+1 to 9 (Cmd+1 to 9 on macOS) show the first
nine machines, and Ctrl+Shift+Page Down and Page Up (Ctrl+Tab and
Ctrl+Shift+Tab on macOS) step through the running ones. To see two machines at
once, use Open in new window in a row's right-click menu: the machine moves to
a window of its own with no library, the row keeps a window mark, and selecting
it in the library says so, with Show window and Bring back. Closing a machine
window with the machine running asks whether to keep it running, power it off
or cancel. There is one library window, and closing it quits. The app
remembers the selection and reopens the windows of machines still running.
The toolbar has Start or Power off, Pause, the pointer mode, the
Console, Settings and the main menu. CPU load, in the main menu, shows the [CPU
panel](#the-cpu-panel). A machine with no graphics opens straight to its
console, and every machine starts on it. See [The console](#the-console).

On macOS a row is the machine's name over its model, or over its state as a dot
and a word when it is not stopped. The title bar names the open machine with
its state under it, and its first toolbar button shows or hides the library
whether it is open or not. The toolbar's Start button becomes the Power off
menu once the machine is up (Pause or Resume, Reset and Force quit are in the
menu), the pointer is one Capture mouse toggle, and Close (Cmd+W) closes a machine or
Console window and is dimmed in the library window. A status bar under a
running machine shows the picture's size and the pointer. The library window
keeps its height while the machine is stopped, so the picture never changes
size when a machine starts. Help > Keyboard shortcuts lists every shortcut,
the keys that release the mouse first.

On Windows the title bar holds only the icon and name. The pane at the left
has a toggle at its top and New machine at its foot, and Delete… in a row's
menu (or the Delete key) sends a stopped machine to the Recycle Bin after
asking. The machine's name and state head the page, with a command bar:
Start, which becomes a Power off button with Pause, Reset and Force quit
beside it, then Console, Capture mouse and Settings. More has CPU load,
Diagnostics, Screenshot, Install IRIX, Keyboard shortcuts, Preferences and
About. A toast takes the place of the status bar for a few seconds, so the picture never changes size. Settings has nine pages for a machine built from modules, and eight for any other. While an install runs the pane shows its
steps instead of the machines. Drop a CD image on the page to change the CD,
or a disk image on the pane to start a new machine from it.

## Machines from an older Origami

A machine made by an older release says **Needs upgrade** in the library and
cannot start. Open it and choose Upgrade (on Linux, its card in the window
offers Upgrade, and a toast says when it is done). This is [`origami config upgrade`](usage.md#upgrading-a-machine):
flash, NVRAM, drives, network settings and the Ethernet address are kept, and
what the guest will notice at its next boot is listed when it is done. A
machine that needs firmware to be rebuilt downloads it. If that fails, the
message gives the `origami config upgrade` command that takes local firmware files.
If an upgrade fails, the reason is shown. The machine file stays as it was unless the upgrade had already rewritten it.
On macOS a failed upgrade that needs firmware offers Choose firmware files…, and a
successful one shows a brief toast naming the machine.

## Create a machine

Choose New machine (the `+` above the library, or Ctrl+N, Cmd+N on macOS).
The dialog has a machine, a disk and a name. The machine entry opens **All
machines**, one entry for each model, grouped by family, which you can search
by name, processor or board. The line under the chosen model, such as "1 CPU ·
R10000 195 MHz · QEMU", opens to its processor, number of CPUs and engine.
**Advanced** holds what most machines leave alone. Its **Model** menu has every
way the model can be built, including the same number of CPUs on more node
boards.

![The Engine list open in the New machine dialog, offering QEMU (Origami) and Iris](images/app/linux-engine.png)

Engine is the emulator that runs the machine. QEMU runs every machine
Origami knows but the Indy, the Indigo2 and the Indigo2 with an R10000 (IP28),
which run only on Iris. Iris is a second, experimental engine. It also runs the
O2, Octane, Octane2, Origin, Onyx, Fuel and Tezro, though most of them
have been tried less there than on QEMU. When a model is offered by one engine
only, the line shows its name instead of a menu.

![New machine with Iris chosen, the O2 model and a name typed](images/app/linux-new-machine.png)

The model is the machine to build: an Octane2, an Origin 200 and so on. It
starts with the fewest CPUs the model comes with. **Name** is the machine's name
and its directory name, and is filled in from the model until you type your own.
Press Create. Creating a machine for the first time downloads its firmware and
checks it.
This is [`origami create NAME --preset PRESET`](usage.md#create-a-machine), and
`origami presets` lists the starter machines.

Disk is the machine's system disk. The choices are a ready-made IRIX disk
(first, when one is offered for the model), install
IRIX from discs, which starts with an empty disk of the size you give (4 GB to
start with) and opens the install assistant, a disk image you already have
(CHD, qcow2 or raw), or no disk.
An Altix runs Linux and has no install assistant:
its choices are a ready-made Linux disk, your own image, or no disk. See
[Altix](#altix).
A Visual Workstation runs Windows: its choices are your own image or no disk. See
[Visual Workstation](#visual-workstation).
Use a disk made for the same kind of machine. An image is copied into the
machine's folder, which keeps your original safe and the machine in one
place, or used where it is. A CHD keeps its changes apart from your file
unless you choose to save into the image. A copy shows its progress and can be
cancelled. A cancelled copy leaves the machine without a disk. The sheet
warns when another machine already uses the file. Origami reads what is on the
disk, such as "IRIX 6.5.30" or "OpenBSD 6.9", or "Unknown", and shows it as the
System card on the machine's page. This is
[`origami drive create` and `origami drive attach`](usage.md#add-a-disk).

To reach an IRIX desktop without installing anything, pick a machine that offers
**Ready-made IRIX disk**; Origami downloads everything it needs. Some machines
have a console only.

Choose **Ready-made IRIX disk** to use an installed IRIX system for the
selected model. When the catalogue has a boot-checked disk for that model, the
dialog lists its IRIX release and size. The dialog says how much free space the disk needs and, where the list
records it, how to sign in. If the list cannot be fetched, the dialog offers
**Try again**. If the disk you chose has gone by the time you press Create,
Origami says it is no longer available, asks you to choose another and makes no
machine.

A machine made from either of two older IRIX 6.5.30 disks, no longer offered,
needs a few commands typed in the console: on a Fuel the sign-in screen [ignores the keyboard and
mouse](#a-fuel-ignores-the-keyboard-and-mouse-at-login), and on an Onyx2 the
[screen stays black](#an-onyx2-starts-but-its-screen-stays-black).

![New machine with the Ready-made IRIX disk chosen](images/app/linux-ready-disk.png)

Create downloads the disk once, checks its SHA-256
and copies it into the machine's folder with its changes kept apart. The
download shows its progress and can be cancelled, and a stopped download
resumes. One that gets no data for a minute stops with a message to try
again. Cancelling the download makes no machine and keeps the part already
fetched. Cancelling the copy that follows leaves the machine without a disk.
The disk must fit the model and both the download folder and the library need
room before it starts. Downloads are kept in one shared folder in the cache directory, with
no size limit and no automatic cleanup, so a second machine starts from the
same file without downloading again. Preferences, Storage lists them with a
Remove button, which asks first and is refused while a disk is being downloaded or copied.
The machine gets its own copy because the CHD driver keeps its
changes beside the image file and offers no way to put them elsewhere.

Advanced holds the machine ID and the Ethernet address. The ID is the
lowest free number from 1 to 2999 and makes the serial number, host id and
Ethernet address, so two machines in one folder never share them. Choose
another number, or give an address of your own for a machine that will sit on
your network. The sheet says why a number or address cannot be used. It is
`origami create --emu-id` and `--mac`.

### IRIS Indigo

New machine lists the R4000 Indigo, with Entry graphics, and downloads its
PROM. It has no ready-made disk. On a computer, choose Install IRIX from discs
for IRIX 5.3 or 6.2. We've installed both in the Linux app; allow about an hour.
On Android, which has no install assistant, choose a disk image you already
have. IRIX can't turn an Indigo off: after it says "Okay to power off the system
now", choose Power off.

### Altix

The Altix 330, 350, 450, 4700, 3300 and 3700 Bx2 are Itanium computers that run
Linux. The app offers the 330 and 350 with one processor, the 450 and 4700 with
one blade of two, the 3300 with two nodes of two processors and 2 GB each, the
3700 Bx2 with four such nodes, and downloads their firmware. It also offers the
Prism, with two such nodes; the Prism has no screen in Origami yet, and what
this section says about the Altix machines goes for it too. Choose **Ready-made Linux
disk** for Debian 7.11, then press Start. They have no screen, so you use them
through the [console](#the-console): sign in as `root`; there is no password.
All have Power off only. Shut Linux down first: type `poweroff` at the console, wait for
"Power down", then press Power off. An Altix can stay on after that message,
and may print "BUG: soft lockup". Your disk is safe by then.
Choose **No disk** to start without a system disk. On Linux,
the Altix 350 may take about half a minute after the login
prompt to get a network address.

### Visual Workstation

The Visual Workstation 320 and 540 are SGI's Windows PCs. The app offers each with
one processor and 256 MB of memory, and downloads the firmware. There is no
ready-made disk and no Windows installer: choose **Use a disk image I already have**
and pick a disk that already has Windows NT 4.0 or Windows 2000 installed for that
model. Windows from an ordinary PC won't start, because these machines have SGI's own
chipset and firmware instead of a PC BIOS. On a computer you can choose **No disk**
to look at the firmware.

Origami sets the firmware to start the Windows on the disk, and does so again when
you change the system disk in Settings, which clears the firmware's other saved
settings. If it can't tell which Windows that is, New machine and Settings ask. If it
finds no Visual Workstation Windows it says so, and you can still use the disk.

The mouse depends on the Windows.

With NT 4.0, a click on the picture captures the mouse. Press Ctrl+Alt
(Control+Option on a Mac) to get it back, or choose *Follow my mouse* instead. On
Android, touch starts as a trackpad, and a click captures a connected mouse. For now
the pointer isn't drawn while it is over text.

With Windows 2000, your computer's own pointer stays in view over the picture and
Windows follows it, because Origami can't always show Windows 2000's own pointer.
Capture is off for these machines. On Android, touch goes where your finger is and
the trackpad is off too. Press and hold for a right click. Some of Windows's own
pointer shapes, such as the hand over a link, can appear as well as yours.
Windows follows your pointer once it has started. If it never does, remove the disk
in Settings, add it again and give the other answer for which Windows it is.

A machine keeps the pointer that fitted its disk when you added the disk. If you
change the Windows on it, remove the disk in Settings and add it again.

They can use **Shared (NAT)** networking or none, and have no shared folders. On
Android they have no network yet.

Shut Windows down before you choose Power off. Windows 2000 then turns the machine
off by itself. NT 4.0 stops at "It is now safe to turn off your computer", and
waits for you to choose Power off.

## Start it

Before starting a machine made from a ready-made disk, check its page for
sign-in instructions. The app shows them when the catalogue provides them
for that disk. A clone, an imported machine or one made before 0.11.0 may not show
them: open New machine, choose the same machine and ready-made disk, read the
sign-in shown there, then cancel.

Select the machine and press Start (Ctrl+Shift+R, Cmd+R on macOS). The
machine's page shows what the start is doing while the emulator launches: the
emulator, then the screen, and the newest line from the console. Until the
machine is up, the button reads Cancel start rather than Power off. Cancel start
ends the machine at once, like pulling the plug, so changes it hasn't saved yet
can be lost.

On Linux, macOS and Windows, if the computer has less free memory than the
machine needs, the app asks before starting it.

![The starting screen](images/app/linux-starting.png)

When the guest draws, its screen replaces the page. This is an Octane2 that has
booted IRIX from its ready-made disk, at the sign-in screen. A first start can
take many minutes. We have seen 7 on a Linux computer. It can take a long time
on a phone.

At the IRIX sign-in screen, sign in. The machine's page says how while the
machine is stopped, except for some of the disks offered for an Origin 200 or 2000.
On the other ready-made IRIX disks it is `root`, with no password.

![An Octane2 at the IRIX sign-in screen](images/app/linux-running.png)

The picture goes from the emulator to your GPU without the CPU copying it
where the platform allows. If it cannot, the app copies it instead, and
[Diagnostics](#diagnostics) says why.

The picture fills the window at any size, keeping its shape. macOS and Windows
draw in-between sizes sharp: each guest pixel stays flat and blends only at its
edge. Linux still smooths sizes between whole steps above 1x. Whole steps, Actual
Size on a 1.5x display among them, stay unsmoothed.

Click the screen to type and use the mouse in the guest. The pointer button in
the toolbar picks how the mouse works. *Follow my mouse* makes the guest's
pointer track yours while it is over the screen. *Capture on click* takes the
mouse and keyboard when you click and hands them back on Ctrl+Alt (Linux).

Power off, Reset and Force quit ask first, and the safe answer, Cancel, is the
default. Power off is like pulling the power cord, so shut the system down
first. To shut IRIX down, choose **Show console** (**Console** on Windows), press Enter, sign in as `root`,
type `halt -p`, wait until the text stops, then choose **Power off**. The
emulator then saves its disks, which can take several minutes. The app waits
while the save makes progress. Force quit ends the emulator at once, and changes
not yet saved may be lost. On macOS, Force quit is unavailable while a save is
moving: on the machine's page, in the toolbar's power menu and in the Machine
menu. If a power off makes no progress for 30 seconds, or a save for 3 minutes,
the app offers it. When you quit the app with machines running, Keep running
leaves them going without it.

A machine with more than one screen, such as an Onyx2 with two graphics pipes,
has a Monitors menu: in View on macOS, in More on Windows and under View in the
main menu on Linux. The machine's own page shows one monitor and the others
open in windows of their own, so you can put each on a display of yours. A
window's title says which monitor it is, and so does the bar under the picture.
The mouse and keyboard go to the monitor you are using. Closing a monitor's
window leaves the machine running.

## The console

![The Console window showing IRIX booted to its login prompt](images/app/linux-console.png)

A machine shows its screen or its serial console, and the Console
button (Ctrl+Shift+O, Alt+Cmd+C on macOS) switches between them. It is a real
terminal, so IRIX's tools see colours, function keys and wide characters, and
it keeps at least 5000 lines of history. Each run starts with a clean console. On
Linux, select with the mouse and copy with Ctrl+Shift+C, paste with
Ctrl+Shift+V or Shift+Insert, and scroll back with the mouse wheel or
Shift+Page Up. Each machine keeps its own choice and its own terminal, with its
scrollback and selection, while the machine runs. A machine with no screen
has the console only, and the button says so.

Show console panel (Show Console Panel on macOS) puts the console below the
screen instead: it is in the View menu on macOS, in More on Windows and in
the main menu on Linux. Both are then in view and **Show console** is off.
Console in new window (the Window menu on macOS, More on Windows, the main
menu on Linux) opens the same terminal in a window of its own, for a second
monitor. It stays where it is when the machine shows the screen, and while it is
open **Show console** brings it forward. Whether the panel is open, and
its height, are remembered for each machine.

A machine that has a screen starts on the console, so the PROM's and
IRIX's startup messages are in front of you, and moves to the screen by
itself once the screen has shown a picture with some content (more than one
colour) for two seconds. It never moves while you are using the console: it
has the keyboard focus, you typed in the last five seconds, text is selected,
it is scrolled back, or it waits for you at the firmware's menu or command
monitor prompt or at an install step. Instead the app says "The screen is
ready", with a Show screen button, and does not switch later by itself. A
machine whose PROM console is graphics starts on its screen. A new Onyx2,
Onyx 3000 or Onyx 3400 starts on the console, since its PROM talks on the
serial line until you change that. Starting or
resetting the machine starts over on the console, and so does a reboot inside
IRIX when the emulator reports it. Showing the console releases a captured
mouse.
The switch is announced to screen readers, and the console fades in unless
the system asks for reduced motion.

A `reboot` typed inside the guest is not always reported, on either engine. The
machine then stays on the screen. Reset in the app always returns to the
console.

A machine whose console is set to a serial line prints its PROM and system
messages here. One whose console is graphics prints little. Choose the line in
Settings, on the Startup & firmware page, or with
`origami config nvram -m MACHINE set console=d`. See
[Which serial line is the console](usage.md#which-serial-line-is-the-console).
On a new machine's first boot the PROM warns about the NVRAM checksum, which
is normal. A machine with no disk also reports failed disk diagnostics until an
operating system is installed.

## Sound

**Mute** silences a running machine on your computer without changing the
guest’s audio settings. Choose **Unmute** to hear it again.

## Pause and resume

![A paused machine, with the Resume button in the toolbar](images/app/linux-paused.png)

Pause (Ctrl+P on Linux and Windows, or the Machine menu on macOS) freezes
the machine in place. Its state reads Paused and the toolbar button becomes
Resume (on Linux the picture is dimmed with a Resume button over it). Resume carries on where it left off.

## Screenshots

While a machine runs, choose Screenshot: in the main menu on Linux, in More on
Windows, or in the Machine menu on macOS (Cmd+Shift+S). The app saves the
guest's screen as a PNG in your Pictures folder, named like `octane2 2026-11-18
at 14.30.05.png`. It is the guest's own picture, not a capture of your window.
In a monitor's window it saves that monitor. Linux shows a toast with a Show in
Files button. Windows shows a toast with a Show in Explorer button, and macOS
announces the file and can reveal it in Finder.

## Diagnostics

![The Diagnostics window for a running machine](images/app/linux-diagnostics.png)

Diagnostics (Ctrl+Shift+L, Alt+Cmd+L on macOS, the row's right-click menu, the
main menu or, on Windows with nothing selected, the empty page) is the app's
window and opens with no machine selected. It has a Versions
group (Origami, QEMU, iris and Instigator), a This computer group (operating
system, processor, architecture, memory, graphics and the renderer), and,
when a machine is selected, a group for it: its model, engine, status,
details, the last error, each display with its size and whether it has a
picture, the console's connection and how many frame updates the screen has received and
shown. A running machine adds the engine's own version (the one that is
running, which for a machine left running may not be the one bundled), when
it started and how long ago, how many times it has reset (the guest's own
resets and the ones you asked for) and the CPU use, how many of the host's
cores the whole engine process is keeping busy, such as `1.1 cores` (it reads
Reading... until it has two samples). Every machine adds its folder and its log
files with their sizes, and a running one has its command line under a
closed Command line heading, to open and select. Home folders show as `~`.
The report does not look up your login name, this computer's name or its
addresses, but the command line carries the machine's own network settings.
Times are in UTC. Copy report puts all of it on the clipboard, and
Show logs reveals the machine's logs folder. Attach the report to a bug
report.

About lists the same versions under its version line. Clicking them, Ctrl+C
in About (Cmd+C on macOS) or, on macOS, Help > Copy Version Information
copies them with the operating system and says Copied. A machine that cannot
start ends its Show details with the versions.

When a machine stops unexpectedly, the report's Details and Last error say why.

## The CPU panel

![The CPU panel under a running machine's picture](images/app/linux-cpu-panel.png)

CPU load (in the main menu on Linux) shows a bar for each emulated CPU under the picture, drawn in
the style of IRIX's `gr_osview`: a title and a coloured legend over a framed
bar cut into user (blue), sys (red) and spare (green), with a ruler marked in
tenths. The numbers are measured on your computer, not inside the guest, so
they show how hard the emulation works, not what IRIX reports. Spare is the
share of a host core the CPU's thread did not use. `gr_osview`'s interrupt,
wait, memory and graphics bars need a view inside the guest and are not shown.
The panel updates twice a second while it is shown and does no work when
hidden.

## Settings

![A machine's Settings window](images/app/linux-settings.png)

Settings (Ctrl+Shift+I, Cmd+I on macOS) edits the selected machine's file:
its name, processor and memory, graphics, drives, network, shared folders, startup and firmware, and input.
The Network page picks how the machine connects: Shared (NAT), Private,
Bridged or Off. Bridged gives the machine its own address on your network
through a tap device on Linux and Windows, or socket_vmnet on macOS.

Before you use Bridged, set a root password. Start the machine, sign in as root and run passwd. Without one, anyone on that network can sign in as root.

Its two fields are named in plain words, Network adapter (Network connection on
macOS) and Address for shared folders, each with a line saying what it takes.
How to set this up gives the steps and the commands to copy. It also shows the
machine's Ethernet address, which you can copy but not change, and the private
subnet under Advanced. After a change that moves the machine to a different
network, the page shows the command that makes the guest forget its old
address. This is [`origami net set`](usage.md#join-a-real-network).

For QEMU machines that offer **GPU-accelerated graphics** on the Graphics
page, the change takes effect the next time you start the machine.

The General page also lists the engines. Pick one to move a stopped
machine to it. An engine that cannot run the machine is greyed out with the
reason, and one that would build it differently says how. If the machine's file
records a part number or revision, **Start with stand-ins…** asks before it
starts the machine with the engine's own part instead, for that run.

An engine may not be able to see the changes saved on the other one, as with a
machine made from a ready-made disk. You can't pick that engine until you press
**Copy the disks and move…**, which copies the disk and your changes into a new
image. This can take a few minutes and needs as much free space as the disk; the
old image isn't changed. From the command line, move a machine with
[`origami config set --engine`](usage.md#choosing-the-engine).

The Modules page is there for a machine built from modules, such as an Origin
3400. It lists each module with the processors on its node boards, and each
cable. You can add, move and remove both, or go back to the standard cables. A
change the engine refuses is not made, and the reason is on the module or cable
it is about. This is [`origami config modules`](usage.md#modules). New machine
does not ask for modules: make the machine first, then change them here. The page
is available on desktop for machines whose engine supports changing modules.

![Settings at Network, with Bridged chosen and its fields open](images/app/linux-network.png)

The page also holds port forwards from the host to the guest. Shared folders
shares a folder of this computer with the guest over NFS: pick the folder, give it a
name, and the page shows the commands to run as root in the guest to mount it,
with Copy. Run them again each time IRIX restarts. This is
[`origami share add`](usage.md#share-a-host-folder). Startup
and firmware picks the console serial line, the same choice as
[`origami config set --console`](usage.md#which-serial-line-is-the-console). A running
machine refuses edits. Stop it first, except for the CD-ROM. The Drives page
adds a disk image and inserts a CD-ROM image. Change CD and Eject work while
the machine runs.
Detach asks first. The drive's disk image is not deleted.

## Rename or clone a machine

Rename… changes a stopped machine's name, which is also the name of its folder
and what `origami -m` takes. Clone… makes a second machine from a stopped one,
with its own disks and Ethernet address. It can be cancelled while it copies,
and it leaves out port forwards, TCP port bindings, sockets outside the machine
folder, the shared-folder address and any host ID or serial number override; the
app lists what was left out. Software licensed to the original's host ID will
not run in the clone. Both are in the row's right-click menu, on Linux and
macOS also in the Machine menu, and on Android in the machine's More menu too.
This is [`origami rename` and `origami clone`](usage.md#rename-or-clone-a-machine).

## Remove a machine

Move to Trash… (Delete… on Windows) removes a stopped machine from the library
by moving its folder, with its disks and settings, to the platform's trash. It
is in the row's right-click menu, and on Linux and macOS in the Machine menu
(Cmd+Backspace on macOS). A disk image the machine used in place, outside its
folder, stays where it is and the alert says so. On Android, **Delete** in the
machine's menu removes the machine for good, after asking. There is no trash.

## Drag and drop

On Linux, macOS and Windows, drop a CD image on a machine's page to change its
CD, or a disk image on the library to open New machine with that disk chosen.

## Install IRIX

Machine > Install IRIX… (in More on Windows) opens the install assistant for a
stopped machine.

![The Install IRIX assistant at the Software step](images/app/linux-install-assistant.png)

On macOS the set-up steps (release, discs, software, method, disk and check) are
a sheet. Once the install starts the sheet closes and the guide takes the sidebar,
beside the machine's screen or, on a serial console, its console. A toolbar button
switches the sidebar between the guide and the library. Each step names what to watch
for and what to type, and a serial console marks it done when the prompt shows.
A graphics console has a Done button. Continue is always at the foot, as in the other apps, with the reason beside it when it is off. Pressing it counts the page's steps as done.
On Linux the set-up steps are a window. Once the install starts the guide
opens beside the machine's screen, with finished steps folded to one line and
the current step showing what to watch for and what to type.
New machine can open it for you: choose Install IRIX from discs. It is the app's version of
[Install IRIX](usage.md#install-irix) from the command line. The assistant
gets everything ready, serves the discs and lists each step with the
machine's own release and addresses in it.

Choose the release and profile (IRIX 6.5.30 Standard or Minimal, or 6.5.22).
An Indy or Indigo2 offers 6.5.22, its last release, then 6.2 and 5.3. An R4000
Indigo offers 6.2 and 5.3, and an R3000A Indigo 5.3. Releases 6.2 and 5.3
have the Standard profile only and take no extra software, so their Software step is
skipped.

Then choose where the discs come from: downloaded from the Origami server while the
install runs, or a folder of disc images you already have, which the
assistant checks as soon as you choose it. Tick the software to add after
IRIX, such as MIPSpro, or add a package from a file or an HTTPS address. The
Disk step creates a system disk when the machine has none and asks before it
erases one it has. Check switches the machine to the private installation
network and checks every disc. Check thoroughly also reads the downloaded
ones.

On a machine whose PROM prints on a serial line, a Method step asks how the
install should run. Automatic, the default, types the package commands for
you: at `Inst>` press Install and Origami loads the install script, restarts
the machine, logs in as root and runs `halt -p`, while the Console shows the
guest and is read-only. It types nothing unless the console ends at `Inst>`.
If a conflict or a failed command stops it, the message says so and the guest
waits at `Inst>`: fix it in the Console and press "I fixed it at Inst>" to
finish by hand. If the packages went in but the login or `halt -p` failed,
use the Console to halt IRIX. Continue turns on once the machine has stopped.
Guided shows the commands for you to type. A machine with graphics keeps its
screen as the console, so it is always Guided, and the assistant never
switches a machine's console.

The next three steps start the media server and the machine, then list what
to do: label the disk, start the installer and install the packages. Copy
puts a command on the clipboard. On a machine whose console is a serial line,
Type it sends it to the console for you. A machine with graphics keeps its
screen as the console and is never switched to serial. Show machine brings
the machine forward. The guide uses the machine's own console, and
the machine stays on it while a step waits. The footer shows what the
media server is serving, and says how far the machine has loaded the installer
or the disk tool while it does. It turns red with a Restart button if the
server stops, and with Instigator 0.6.0 or newer says why in the server's own
words. Cancel stops the media server, and in the middle of the
install asks whether to stop the machine too. Quitting the app while the
server runs asks first, because the server stops with the app.

When the machine has stopped after `halt -p`, Finish puts the network back as
it was before the install, stops the media server and closes the assistant.
Closing earlier offers the same on a stopped machine, and a machine left on
the installation network offers it the next time you open the assistant.
Reopening on a machine that is already set up starts at the Disk step, with
Start over to begin again. Install IRIX is for machines that run IRIX.

## About

![The About window](images/app/linux-about.png)

About shows the version, who made Origami and the project link. Its
Acknowledgements button lists what Origami is built on (QEMU (Origami) with the link to
the source of the bundled build, Iris, Ghostty's terminal library and
Instigator), the thanks, and each photograph and the artwork with its licence.
Its Licences button opens the full text of every licence bundled, grouped by
licence with the components under each, and a search box.

![The Acknowledgements window](images/app/linux-acknowledgements.png)

![The Licences window](images/app/linux-licences.png)

## Android

The Android app runs machines on QEMU and iris on an Android 11 or later phone
or tablet with a 64-bit ARM processor. It is built on the same core as the desktop apps, with a layout for phones and one for tablets.
The `origami` command and the Install IRIX assistant are not part of it.

To install it, download `origami-<version>-android-arm64.apk` from the
[release page](https://github.com/irixfans/origami/releases) and open it in
Files. Android asks you to allow installing from that app the first time.
Releases are signed with one key, so a newer APK installs over an older one and
keeps your machines. Android may show a warning for an app that is not from a
store.

Or add Origami's F-Droid repository to F-Droid (Settings, Repositories):
`https://irixfans.github.io/origami/fdroid/repo`, with the index fingerprint
`2EE4D65E43A8D2E5A0A0A67AD55EC603CB8A7FD705ECFE9A439A110B8A6191D8`. It carries the
newest three full releases (not release candidates), the same APKs as the release
page, so either source updates the other. The fingerprint is of the
key that signs the repository's index, not of the APK's key.

Machines live in the app's private storage. Uninstalling Origami deletes them,
and Android's backup and phone-to-phone transfer leave them out. Before you
uninstall or move to a new phone, power off each machine and **Export** it, then
**Import** it afterwards.

In **New Machine**, open **All
machines** to search by model, processor, or board. Tap the line under the
chosen model to change its processor, number of CPUs or engine.

A configuration
the device cannot run stays visible under **Unavailable for setup**. A model
with no ready-made disk is listed under **On this phone** (**On this tablet**)
with "No ready-made disk fits. Choose a disk image.": pick it, then choose your
disk image from Files. Iris configurations with a TCP-only console, including Fuel,
need a desktop.
When a device cannot spare the usual amount of memory, the picker defaults
to a smaller supported size that fits. The app checks memory again before
starting a machine.

Choose a compatible ready-made disk or pick a disk image from Files. Origami
downloads and verifies ready-made disks and asks before using mobile data.
Iris includes its PROM. For QEMU, Origami downloads the firmware where
available. If the configuration asks for a ROM file, choose it from Files.
The app copies a chosen image into private storage, leaving the original
intact. Leave room for both copies. Settings can add a disk or change the CD
later. **Import** and **Export** in the library move a machine through Files.

New machines start offline. SGI's MIPS machines, on either engine, and the
Altix and Prism support **Shared (NAT)** networking. Visual Workstation
machines have no network on Android.
In **Settings → Network**, a stopped machine using Shared (NAT) can add or
remove TCP and UDP port forwards. Connect to a forwarded port at
`127.0.0.1` on the Android device. Saved forwards are inactive in other
network modes.

A running machine fills the screen, with a toolbar over the picture. Touch
works as a trackpad, where dragging moves the pointer and a tap clicks, or as
direct touch, where the pointer goes where you touch. Choose in Preferences or
the toolbar. Extra keys, Type text and a hardware keyboard and mouse cover the
keys a touchscreen lacks, and the picture zooms and pans. The **Show console** button
switches to the serial console, which has its own scrollback, Copy and Paste.
Glide typing, Japanese and Chinese don't work in that console; copy the text and
paste it instead.
A machine with several monitors shows one at a time, and the monitor button
switches between them.

A machine keeps running when you leave the app, and its notification, with
Pause or Resume, opens it again. Preferences can pause machines in the
background instead. Several machines can run at once while they fit in memory.
A phone that gets hot pauses its machines and offers Resume. If Android stops
the app, the library says the machine was interrupted.

Network in Settings is Shared (NAT), where the guest reaches the internet through
the device, Private, or Off. Bridged is not offered on Android. Settings list a
machine's port forwards and let you add or remove them. Shares attach a
folder that shows in Files and gives the commands to mount it. The CPU
load strip, Diagnostics and About work as on the desktop, and the **Copy version
information** button in About copies the versions for a bug report. About's Licences lists
what the app bundles, including the console font, which only the Android app
ships.

## Troubleshooting

### The first start seems stuck

Give it time. These are times to `login:` from our test runs. Yours will
differ.

| What | Where | Time |
|---|---|---|
| Altix | Apple silicon Mac | about 1 minute |
| Altix | Linux | about 2 minutes |
| Altix 330 or 350 | Windows, from the command line | 3 to 3½ minutes |
| IRIX, on iris | Linux with an RTX 4090 | 3 to 7 minutes |

### The screen stays on "Starting up the system..." or black

Before 0.11.0, on Linux, this can happen after **Power off** and **Start**. Quit
Origami, choose **Keep running**, open it again and press **Reconnect**.

Otherwise choose **Show console** (**Console** on Windows). If it ends in `login:`, the machine is up.
Choose **Show screen** (**Console** on Windows) to go back to the screen.

An Altix has no screen. Use its console. For an Onyx2, see
[below](#an-onyx2-starts-but-its-screen-stays-black).

### The screen stays black, but the console shows `login:`

IRIX can be up while the program that draws its screen isn't running. An Altix
has no screen, so this isn't about an Altix. For an Onyx2 made from the older disk
`ip27-uber-b5fa25dc`, use [the steps below](#an-onyx2-starts-but-its-screen-stays-black)
instead.

Try this when the console has shown `login:` for ten minutes and the screen is
still black. In the console, sign in as `root` (most ready-made disks
have no password). While a new machine is stopped, its page says how to sign in. Then type these two commands:

```
/usr/gfx/stopgfx
/usr/gfx/startgfx
```

Then choose **Show screen** (**Console** on Windows), and wait. The sign-in
screen can take five minutes or more to appear.

### The sign-in screen ignores the keyboard or mouse

Click the screen first. On an Onyx 3000 made from the older disk
`ip35-uber-48e7ad79`, sign in on the console instead. It uses the same disk as the
[Fuel below](#a-fuel-ignores-the-keyboard-and-mouse-at-login).

To get a captured mouse back, press Ctrl+Alt (Control+Option on a Mac).

### No network

- Open **Settings**, **Network** with the machine stopped, and check it isn't
  **Off**.
- On Android, a new machine starts with networking off. Choose **Shared (NAT)**.
- On Android, no Visual Workstation has a network.
- On an Altix 350, wait half a minute after `login:`.

### "timer tick before it's due" on an Altix console

The lines are harmless. They mean the computer is busy. Press Enter to show the
prompt again. If they keep hiding it, type `root` anyway and press Enter.

### Not enough memory

- Asked **Start NAME without enough free memory?** Close other programs, or
  choose **Cancel** and give the machine less memory in **Settings**.
- **Needs more memory than this device has** (Android): choose a smaller machine
  or a computer.
- **Origami couldn't check the memory available on this device.** Try again.

### Not enough disk space

The message says how much is needed and how much is free, in the download folder
or the library folder. Free that much on the drive that holds that folder. In **Preferences**,
**Storage**, **Remove** deletes downloaded disks. Machines keep their own
copies.

### A disk or firmware download fails

- **Connect to the internet to ...**: connect, then try again.
- A download that stopped: start it again. A disk carries on where it left off.
- **The download is damaged. It was deleted. Try again.** Start it again.
- **The downloaded disk is damaged.** Remove it in **Preferences**, **Storage**,
  then try again.

### The app or a machine won't run on this computer

- Linux: Origami needs glibc 2.39 or newer.
- Linux without Vulkan: nothing to do. The app copies the picture without the
  GPU, and Diagnostics says why.
- macOS: Origami needs macOS 15 or newer.
- Android: you need Android 11 or newer, a 64-bit ARM processor and Vulkan 1.1.

### Windows: creating a machine fails and your user name has accented letters

Before 0.13.4, an Octane, O2 or other machine that uses the QEMU engine could
fail to be created or started when its folder, or the folder Origami downloads
firmware to, had a letter such as é or Japanese characters in its path. Both are
in your user folder, so a user name such as Renée was enough. Update Origami.

The update fixes this on Windows 10 version 1903 and later and on Windows 11.
On Windows 10 version 1809, keep both folders somewhere with plain names:

1. Open Start, type `cmd`, and press Enter. Run
   `setx ORIGAMI_CACHE_DIR C:\Origami\downloads`, then sign out of Windows and
   back in.
2. In Origami, open **Preferences**, type `C:\Origami\Machines` under **Choose
   the folder that holds your machines**, and choose **Save**.
3. With the `origami` command, create machines under `C:\Origami\Machines`.

Machines you already have stay in the old folder. To see them, shut them down,
close Origami, and move their folders to the new one.

### The computer is busy while the machine is idle

Choose **Pause**, and **Resume** when you want it back.

### Report a problem

Open [an issue on GitHub](https://github.com/irixfans/origami/issues) with:

1. What you did, what you saw and what you expected.
2. The report: **Diagnostics**, with the machine selected, then **Copy report**.
3. On a computer, the log files: **Show logs** in Diagnostics.

The report includes the machine's network settings. Read it and the logs before
you post them.

### A Fuel ignores the keyboard and mouse at login

This affects a Fuel made with the older ready-made IRIX 6.5.30 disk
`ip35-uber-48e7ad79`, which New machine no longer offers.
The sign-in screen appears, but typing and clicking do
nothing. The disk remembers the keyboard and mouse of the computer IRIX was
installed on, so IRIX ignores yours. You can correct that once by typing three
commands. Your own files are not touched.

The commands go in the machine's console, a text window where IRIX takes typed
commands. It works even though the sign-in screen does not.

1. Start the machine and wait for the sign-in screen.
2. Choose **Show console** (**Console** on Windows) in the toolbar, or press Ctrl+Shift+O
   (Option+Command+C on a Mac).
3. Click in the console and press Enter. You see a line ending in
   `console login:`.
4. Type `root` and press Enter. No password is needed unless you have set one.
5. When you see `TERM = (vt100)`, press Enter. IRIX is ready when the last line
   looks like `my-fuel 1#`, with your machine's name.
6. Type or paste these lines one at a time, and press Enter after each. Type
   the first line only once, because it keeps a copy of the original file.

   ```
   cp -p /etc/ioconfig.conf /etc/ioconfig.conf.saved
   egrep -v '/(keyboard|mouse)$' /etc/ioconfig.conf.saved > /etc/ioconfig.conf
   init 0
   ```

   The first two print nothing when they work. If either prints a message, stop
   there and do not type the next line. The last one shuts IRIX down.
7. Wait about a minute for IRIX to shut down, then choose **Show screen** (**Console** on Windows). You
   see a menu of pictures that begins with Start System.
8. Choose **Power off**, and confirm it. The app warns that this is like
   pulling the power cord. That is safe here, because IRIX has already shut
   down.
9. Choose **Start**. The sign-in screen comes back after a minute or two, and
   typing and clicking work.

### An Onyx2 starts, but its screen stays black

This affects a machine made with the older ready-made IRIX 6.5.30 disk
`ip27-uber-b5fa25dc`, which New machine no longer offers.
IRIX runs, but the disk has the graphical login switched
off. You can switch it on once by typing two commands. Your own files are not
touched.

The commands go in the machine's console, a text window where IRIX takes typed
commands.

1. Start the machine. If the console is not showing, choose **Show console** (**Console** on Windows) in
   the toolbar, or press Ctrl+Shift+O (Option+Command+C on a Mac).
2. Wait for a menu headed System Maintenance Menu, which ends in `Option?`.
   This can take three or four minutes. Click in the console, type `1` and
   press Enter. If IRIX starts without showing the menu, carry on.
3. Wait until you see a line ending in `console login:`, then type `root` and
   press Enter. No password is needed unless you have set one.
4. When you see `TERM = (vt100)`, press Enter. IRIX is ready when the last line
   looks like `my-onyx2 1#`, with your machine's name.
5. Type or paste these lines one at a time, and press Enter after each.

   ```
   chkconfig windowsystem on
   init 6
   ```

   The first prints nothing when it works. The second restarts IRIX.
6. Wait about four minutes, or longer on a slow computer, then choose **Show
   screen** (**Console** on Windows). The sign-in screen is there.

From now on the sign-in screen appears whenever IRIX starts. If the machine stops
at the System Maintenance Menu when you start it, type `1` and press Enter in
the console, as in step 2.

### A machine stops at the System Maintenance Menu

A machine made with your own disk image, or by an older version of Origami, can
stop at the System Maintenance Menu (`Option?`) in the console instead of
starting IRIX on its own. Click in the console, type `1` and press Enter to
start IRIX.

## The same from the command line

The same machines work from the CLI, on the same directories:

![origami presets, listing the presets](images/app/cli-machines.png)

![origami create and config validate](images/app/cli-create.png)

![origami run detached, then info and stop](images/app/cli-run.png)

`origami presets` lists the presets, `create` makes a machine, `run` starts
it and `ps`, `info`, and `stop` follow it. [Using Origami](usage.md) covers the
rest.
