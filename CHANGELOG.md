# Changelog

## Unreleased

Fixes:
- `origami input click`, `move` and `drag` put the pointer where you say on a
  machine whose pointer Origami steers, such as a Tezro at the IRIX login screen.
- Quitting Origami on macOS while a machine's disk is being saved now says so
  and offers Keep Origami open. The machine still powers off.
- On macOS, Force quit is unavailable while a machine's disk is being saved, on
  the machine's page, in the toolbar's power menu and in the Machine menu, for
  as long as the save is moving.

## 0.13.5 - 2027-01-02

**Before you update on Windows or Android, shut down your machines and power
them off.** On Windows, the installer checks for machines that are still running
and waits for you to power them off. Saving a large disk can take several
minutes. Wait for it, and don't use Force quit.

If you are updating from 0.13.0 on Windows: it shows a machine that you left
running as stopped. Press Start to get back to it, then shut it down. For a
machine on the Iris engine, such as an Indy, run `origami stop --halt -m` with
its name in a terminal instead. If that can't halt it, leave out `--halt`: this
is like pulling the power cord, and files that IRIX hasn't saved yet can be lost.

This release fixes updating on Windows, ejecting CDs and powering off during a
long save, and lets more machines use a network on Android.

Features:
- Android: every SGI MIPS, Altix and Prism machine on QEMU can use Shared (NAT)
  networking, not only the Octane and Octane2. New machines still start with
  networking off.

Fixes:
- Windows: the installer asks you to power off running machines before it
  updates Origami. It used to stop them without asking. A silent install stops
  with an error if a machine is running.
- On QEMU, Eject takes the disc out and keeps the CD drive, and a machine with
  an empty CD drive starts. Settings doesn't offer Eject when the drive is
  empty. To remove the drive, use Detach.
- Powering off a machine no longer fails after 30 seconds while its CHD disk is
  still being saved. Origami waits as long as the save makes progress. Shut down
  waits in the same way.
- Linux: a machine that was left running still reads "Left running" when
  Reconnect or Power off fails. It read "Stopped" or "Stopped unexpectedly"
  until the window lost and regained focus.
- Linux: an Iris machine that was left running reads "Left running" as soon as
  you open it. It read "Stopped" until the window lost and regained focus.
- Linux: two changes made quickly in a machine's Settings are both applied,
  one Settings window stays, and a refusal or advice from either is shown. The
  second change could be refused, or a second window opened showing an old
  value.

## 0.13.4 - 2027-01-02

**Before you update on Windows or Android, shut down your machines and power
them off.**

If you are updating from 0.13.0 on Windows: it shows a machine that you left
running as stopped. Press Start to get back to it, then shut it down. For a
machine on the Iris engine, such as an Indy, run `origami stop --halt -m` with
its name in a terminal instead. If that can't halt it, leave out `--halt`: this
is like pulling the power cord, and files that IRIX hasn't saved yet can be lost.

This release fixes creating and starting machines on Windows when your user name
has accented or Japanese letters.

Fixes:
- Windows 10 version 1903 and later, and Windows 11: you can create and start
  an Octane, O2 or other machine that uses the QEMU engine when your user name
  or a folder has accented or Japanese letters. On Windows 10 version 1809, see
  Troubleshooting in the app guide.

## 0.13.3 - 2027-01-02

**Before you update on Windows or Android, shut down your machines and power
them off.**

If you are updating from 0.13.0 on Windows: it shows a machine that you left
running as stopped. Press Start to get back to it, then shut it down. For a
machine on the Iris engine, such as an Indy, run `origami stop --halt -m` with
its name in a terminal instead. If that can't halt it, leave out `--halt`: this
is like pulling the power cord, and files that IRIX hasn't saved yet can be lost.

This release fixes two faults in how a machine's picture is shown.

Fixes:
- When a machine restarts or changes its screen resolution, Origami no longer
  covers the blank screen with "No picture yet" and a Power off button. It waits
  for the picture to come back first: 25 seconds on Linux and Windows, 90 on
  macOS and Android.
- Android: on a phone held upright, an O2's IRIX sign-in screen no longer comes
  up stretched.

## 0.13.2 - 2027-01-02

**Before you update on Windows or Android, shut down your machines and power
them off.**

If you are updating from 0.13.0 on Windows: it shows a machine that you left
running as stopped. Press Start to get back to it, then shut it down. For a
machine on the Iris engine, such as an Indy, run `origami stop --halt -m` with
its name in a terminal instead. If that can't halt it, leave out `--halt`: this
is like pulling the power cord, and files that IRIX hasn't saved yet can be lost.

This release fixes faults in starting, stopping and setting up machines.

Fixes:
- A newly started machine no longer stays on its text console after its screen
  has come up. This was seen on Windows with new Octane2 machines.
- Settings open again for a machine whose CD image was deleted or moved, and you
  can change them. The drive says "file not found", and you can choose another CD
  there. Start still refuses while the file is missing.
- Windows: Ctrl+C in a terminal stops a machine started with `origami run`, and
  so does closing the window. Ctrl+C used to end Origami and leave QEMU running,
  and the next start could be refused. Neither shuts IRIX down, so do that first.
  With a CHD disk, use Ctrl+C and wait for the prompt to come back, which can
  take minutes. Closing the window can interrupt saving the disk, which the next
  clean stop then completes. This is for machines on the QEMU engine; one on the
  built-in Iris engine still ends at once on Ctrl+C.
- Windows: a machine started with `origami run -d` keeps running after Ctrl+C in
  the terminal that started it, or when you close that.
- macOS: keys go to a machine you start as soon as its picture appears.
  Sometimes what you typed stayed in the library list until you clicked the
  picture or pressed Return.
- Linux: an Iris machine no longer stays on "Starting" when you select another
  machine while it starts.
- Linux: error messages, names and paths that contain `<` or `&` are shown as
  written instead of disappearing.

## 0.13.1 - 2027-01-01

**Before you update on Windows or Android, shut down your machines and power
them off.**

On Windows, 0.13.0 shows a machine that you left running as stopped. Press Start
to get back to it, then shut it down. For a machine on the Iris engine, such as
an Indy, run `origami stop --halt -m` with its name in a terminal instead. If
that can't halt it, leave out `--halt`: this is like pulling the power cord, and
files that IRIX hasn't saved yet can be lost.

On Linux, macOS and Windows, you can get back to any machine that you left
running when you closed Origami. On Android you still can't.

Fixes:
- Windows: a machine left with "Keep running" shows as left running when you
  open Origami again, with Reconnect and Power off. It used to show as stopped,
  with no Power off.
- Linux, macOS and Windows: you can reconnect to a machine on the Iris engine
  that was left running. Start used to refuse with "stop the machine before
  starting it again".
- Windows: the cube on a starting machine's page is no longer drawn over New
  Machine and other dialogs.
- Windows: View > Actual size gives the right size for a machine with a long
  name in a narrow window. The picture came out too large.

## 0.13.0 - 2027-01-01

**Before you update on Windows or Android, shut down your machines and power
them off.**

New Machine has a shorter list, with one row for each model. On Android, making a
machine copes better with no network, or with losing it part way. On Windows
and the Mac, faults that spoiled the window when you made or started a machine are
fixed.

Features:
- New Machine lists each model once. Its processor, number of CPUs and engine
  are on one line under it, which opens to change them. Searching for a
  processor, or a graphics board such as V12, finds every model that can have
  it. "Itanium" now finds the Altix and Prism.

Fixes:
- Android: with a ready-made disk and the machine's firmware already downloaded,
  Create now works with no network and no longer asks about mobile data. When
  something has to be downloaded and there is no network, New Machine says so.
- New Machine starts the disk choice afresh when you switch between a
  Windows machine and an IRIX or Linux one, so one side's disk image is no
  longer offered to the other.
- Android: losing the network while a machine is being made no longer stops it
  without a word. A disk copy carries on.
- A disk download that breaks off says so, and trying again carries on from
  where it stopped.
- Windows: a disk image that can't be read no longer risks closing the app when
  you have already chosen another.
- macOS: making a machine with a ready-made disk no longer leaves its page
  with an empty library and the sign-in hint behind the toolbar.
- macOS: a running Visual Workstation's page no longer stretches past the
  window, leaving the library looking empty.
- macOS: the Ethernet address box shows its pattern, `08:00:69:__:__:__`, in
  full.
- macOS: you can type in New Machine's search box as soon as the list opens.
- Windows: starting a machine no longer opens a black console window over
  the app. Closing that window stopped the machine.
- Windows: with no machines yet, the cube is no longer drawn over New Machine
  and other dialogs.
- Windows: when a disk image needs you to say which Windows is on it, New
  Machine scrolls to the question.

## 0.12.0 - 2026-12-31

**Before you update on Windows or Android, shut down your machines and power
them off.**

This release adds more SGI machines, and new machines with a ready-made disk now
start IRIX by themselves.

Breaking:
- Android, F-Droid: the repository has moved, and the old address gets no more
  updates. F-Droid doesn't tell you: it says your apps are up to date. In
  F-Droid's Repositories, delete Origami, then add
  `https://irixfans.github.io/origami/fdroid/repo`. Origami and your machines
  stay on the phone.

Features:
- Visual Workstation 320 and 540: SGI's Windows PCs. Choose a disk image of your
  own that already has Windows NT 4.0 or Windows 2000 installed for one; Windows
  from an ordinary PC won't start. Origami downloads the firmware. They have no
  network on Android yet. Sign in with the Ctrl+Alt+Del button (on Android, Send
  Ctrl+Alt+Del in the ⋮ menu). On a computer, Windows 2000 keeps your own
  pointer in view and never captures the mouse. With NT 4.0 a click captures the
  mouse, and for now its pointer disappears while it is over text.
- Altix 3300, 450 and 4700: three more Itanium machines that run Linux. The 450
  and 4700 have one blade with two processors; the 3300 has two nodes of two
  processors and 2 GB each. They have no screen, and Origami downloads their
  firmware.
- Altix 3700 Bx2: New Machine offers it, with four nodes, eight processors and
  8 GB. It runs Linux and has no screen, so you use its console.
- Prism: New Machine offers it, with two nodes of two processors and 2 GB each.
  It runs Linux and has no screen in Origami yet, so you use its console.
- On Android, the Altix 3300 and the Prism need a device with 12 GB of memory,
  and the Altix 3700 Bx2 one with 24 GB.
- IRIS Indigo: New Machine offers the R4000 model, with Entry graphics. Origami
  downloads the PROM. There is no ready-made disk: install IRIX 5.3 or 6.2 with
  Install IRIX, or use a disk image you already have. Android has no Install
  IRIX.

Changed:
- Android: the console sends what you type key by key, and Google's keyboard no
  longer changes it or loses letters. Glide typing, and languages typed by
  composing characters, such as Japanese and Chinese, don't work in the console.
  You can paste text instead.
- New Machine: a new server with a ready-made disk now starts IRIX by itself.
  Most servers, such as an Origin, an Onyx2 or a Tezro rack, used to wait at the
  PROM menu until you typed `1`. Machines you already have don't change.
- A new Onyx2, Onyx 3000 or Onyx 3400 opens on its console, where its PROM
  talks, instead of a black screen.
- New Machine opens with no machine chosen, and Create waits until you pick one.
  It says when a machine has no screen, and that an Altix runs Linux, not IRIX.
- Altix 330: it now has a network, including on machines you already have,
  except on Android.
- Altix and Prism: to shut one down, type `poweroff`, wait for "Power down",
  then choose Power off.
- `origami config nvram` reads and changes the PROM settings of an Onyx4, an
  Origin 350, an Origin 3800 and a Tezro rack.
- O2 and O2+ on QEMU: existing machines gain the VICE imaging chip, which real
  ones have, the next time they start. IRIX's JPEG, MPEG-1 and DV converters use
  it.
- O2 and O2+ on QEMU: serial input arrives at the speed IRIX sets for the port,
  and IRIX no longer loses most of a long paste. A few characters can still go
  missing.
- Downloads: Origami, its QEMU and its Homebrew tap are now under `irixfans` on
  GitHub. With Homebrew, install with
  `brew install --cask irixfans/origami/origami`.
- Runtime: this release uses QEMU sgi-origami 11.1.90-27.
- Downloads: every package now includes the x86 emulator, which adds about 9 to
  19 MB, and 40 MB installed on Android.

Fixes:
- Linux app: when a machine's screen can't be drawn, its page now says "Couldn't
  show the picture" and offers the console and Power off, instead of staying on
  "Starting up the system…".
- Linux app: New Machine no longer creates a machine without its disk when you
  press Create while a second disk image is still being read. Add a cable opens
  with both ends empty, and Add waits until you have chosen both.
- Altix and Prism: when Linux stops halfway through its login prompt, Origami
  presses Return for you, unless you have already typed something.
- O2 and O2+ on QEMU: sound playback drops out less often.
- O2 and O2+ on QEMU: IRIX no longer counts hundreds of false input errors on
  the network port during a large copy.
- Origin 3900: it no longer sometimes starts with only one of its node boards.
- InfiniteReality: with the default CPU renderer, 12-bit windows now fill with
  the right colours.
- Every machine now has a picture. Seven had none, among them the O2+, the Altix
  330 and the Altix 350.
- Windows: a QEMU machine no longer writes to a raw or qcow2 image attached with
  `--overlay`, or to its disks in a run started with `--ephemeral`. Windows
  can't keep those changes apart, so Origami refuses to start and says what to
  do.
- Windows: the Arm app and the command-line downloads no longer need Microsoft's
  C++ runtime.
- Android: when the phone runs low on storage, machines still start, and running
  ones keep their controls.
- Android: the Hide keyboard button now hides the keyboard.
- Android: tapping the console brings the keyboard back after Back has hidden it.
- Android: in the console, the Enter, Tab, Esc and Ctrl-C buttons now act after
  the word you're typing, not before it.
- Android: an old red "Stopped" card goes away once a later run of the machine
  has ended.

## 0.11.1 - 2026-12-29

**Before you update on Windows or Android, shut down your machines and power them off.**

Fixes for Linux, Windows, macOS and Android. On Android you can now create an
Indy or an Indigo2.

Breaking:
- macOS: the app needs macOS 15 and won't open on macOS 14. Migration: update
  macOS first, or stay on 0.11.0.

Features:
- Sign-in: a new machine made from a ready-made disk shows how to sign in
  under Start while it is stopped, for most disks. It may not if your machines
  are on a network folder, or if the machine was made before this release.

Changed:
- Bridged networking: Linux, macOS and Windows now tell you to set a root
  password first.

Fixes:
- Android: creating an Indy or an Indigo2 no longer fails with "Permission
  denied" after the disk has downloaded.
- macOS: Origami no longer shows a running machine as stopped when QEMU is
  briefly too busy to answer.
- Android: with the phone upright, fixed a way an O2's sign-in screen could
  come up stretched.
- Android: exporting a running machine now says "NAME is running. Power off to
  export it."
- Android: an Altix 330's network settings now say "This machine has no
  network."
- macOS: the shortcuts list shows the right key for a screenshot.
- Ready-made disks: if the disk you chose is no longer available, Origami
  says so and asks you to choose another.
- Android: if the disk server returns an error, you can still choose from
  the saved list of ready-made disks. With no saved list, the message says
  the list couldn't be loaded.
- Android: checking downloaded disks no longer fails because a disk has left
  the list.
- Linux app: after Create fails or you cancel it, the progress bar and second
  Cancel button go away.
- Linux app: Return creates the machine from the name, machine ID and custom
  Ethernet address fields, also after you open Advanced.

## 0.11.0 - 2026-12-28

**Before you update on Windows or Android, shut down your machines and power them off.**

An O2 can move from QEMU to iris on Linux, with fixes for
Linux, macOS, Windows and the command line.

Changed:
- New O2 on iris: it gets the R10000 195 MHz processor instead of the 180 MHz
  R5000. Existing machines keep theirs.
- O2 on Linux: one with the R10000 195 MHz processor can now move from QEMU to
  iris. In the Linux app, shut the machine down, then
  change its engine in Settings. You can move it back to QEMU the same way.
  Origami may first copy the disks into new
  images, which can take a few minutes and needs free space. From the command
  line, use `origami config set -m NAME --engine iris`; if Origami refuses, run
  `origami drive fold -m NAME DISK` first. The O2+ can't move.

Fixes:
- Linux app: on computers with an NVIDIA graphics card, a machine running on
  iris, such as an Indy or an O2, now shows its picture. Before, it didn't, and
  it could stop other machines' pictures until you restarted Origami. Tried on an
  RTX 4090; AMD and Intel cards haven't been tried.
- Linux app: the picture comes back after you power a machine off and start it
  again.
- macOS: a command no longer ends with no message when a machine's connection
  closes while it is writing.
- Altix 330 on Linux, macOS and Windows: Settings now says the machine has
  no network instead of offering network settings.
- Onyx2 rack: creating one with `--graphics-pipes 2` no longer fails;
  Origami adds the second node board.
- Command line: `run -d --gdb` reports the port it listens on, and the
  built-in iris engine refuses `--gdb` instead of ignoring it.
- Moving a machine between iris and QEMU: `logs/serial.log` follows the
  engine in use. Earlier iris output is kept in `logs/serial-old.log`.

## 0.10.0 - 2026-12-28

Run Linux on an SGI Altix 330 or 350, see every screen of a machine, and
rename or clone a machine from the apps.

Breaking:
- O2: if you changed the `timer-cpu-time` setting yourself from the command
  line, run `origami config upgrade` before starting that machine. Everyone else
  needs to do nothing.

Features:
- Altix 330 and 350: new Itanium machines with one processor that run Linux, in
  all four apps. Origami downloads their firmware; choose the ready-made Debian 7 disk (sign
  in as `root`, no password), your own image, or (on desktop) No disk to start
  at the EFI shell. The 330 has no network, and the 350 has none on Android.
  Both have Power off only. For the Altix 330 with the ready-made Debian disk,
  follow this shutdown sequence. Before you press Power off, type `poweroff` at
  the console and wait for "Power down".
- New Machine: a searchable list of all machines, with the engine under
  Advanced. Ready-made disks show the space they need. The Altix Linux disk
  also shows how to sign in.
- Android: create more kinds of machine from a ready-made disk or your own
  image, choose the engine, and add port forwards. New machines start offline.
  Networking is supported by iris and by Octane and Octane2 on QEMU.
- Linux app: Eject CD works from the menu.
- Screens: a machine with several screens, such as an Onyx2 with two graphics
  pipes, shows them all. Choose one from the Monitors menu to open it in its own
  window. Android shows one at a time, with a button to switch.
- Rename and clone: rename or clone a machine in all four apps, or with
  `origami rename`. A clone gets its own disks, machine ID and Ethernet address.
- Memory: Linux, macOS and Windows now warn when free memory is low and ask
  before starting a machine.
- Saving: If saving a disk gets stuck, Force quit now ends it.
- Shared folders: Linux machines get Linux mount commands instead of IRIX ones.
- Developer tools: `origami presets`, `create` and `drive attach` accept
  `--qemu`, and `guest boot` and `debug status` work with Itanium machines.
- O2: `rm5271-300mhz-1mb` and `rm7000a-350mhz-1mb` processors are available.

Changed:
- Runtime: this release uses QEMU sgi-origami 11.1.90-23.
- Command-line downloads: the `origami-cli-*` archives now include iris, so
  they can run Indy, Indigo2 and octane2-iris.
- Downloads: the downloads include the Itanium emulator, adding about 13 to
  19 MB to each archive (more for the universal macOS app).
- Memory: a new Origin 3000 or Onyx 3000 starts with 512 MiB per node, and a
  new Origin 3900 with 1 GiB. Existing machines keep theirs.

Fixes:
- Force-quitting a QEMU machine, or a QEMU crash, could lose files IRIX had
  saved, and the machine might not start again. It affected ready-made disks on
  Linux and macOS, and blank or qcow2 disks on Linux, macOS and Windows. This is
  fixed, for existing machines too from their next start. A disk that is already
  damaged can't be repaired. Large writes, such as installing software, can be
  slower than before.
- Upgrade: the one-way upgrade warning now appears before you upgrade, and
  Android Export works on a machine that needs an upgrade.
- Export: exporting a QEMU machine that has been started or force-stopped no
  longer fails on `logs/serial.log` or leftover sockets.
- Shared disks: on Linux and macOS, two machines sharing one disk image with `--overlay` can both run; starts that would damage another machine's saved changes are refused.
- CHD disks: copying a compressed disk into a machine brings its `.diff.chd`
  saved changes (Android asks you to fold them in first).
- Disk formats: `origami drive attach` and the apps refuse a qcow2 or CHD disk
  whose file name hides its format.
- iris disks: a run that wrote nothing to a raw disk no longer blocks QEMU
  starts or disk folding.
- Onyx4 with G2: New Machine and the list `create` prints leave out the Onyx4
  with a G2 brick, because IRIX 6.5.30 stops with a kernel fault as it starts.
  Existing machines open as before, and `create --product onyx4-g2` still makes
  one.
- Moved folders: a machine whose folder was moved starts again.
- Stopping: `origami stop --force` and Force Quit no longer kill unrelated
  programs across a shared Linux home folder; on Linux, a separate iris exits
  when its Origami runner dies.
- Windows: when the guest changes resolution (such as VPro V12 starting the
  IRIX desktop), the picture fills its window and clicks land where you point.
- Guest CLI: killing `guest boot` or `guest exec` releases the console, and
  `guest cp --via cdrom` waits for IRIX to mount the CD, scales its timeout for
  large files, and refuses files too large for the serial console.

## 0.9.0 - 2026-12-26

Change what a machine is made of: its modules, its processors, and the engine
that runs it.

Add a second module to an Origin or an Onyx, or change the processors on its
node boards, and IRIX sees the new hardware at the next start. On Linux, macOS
and Windows this is under Modules in the machine's settings. Android doesn't
offer it.

Move a machine between QEMU and the built-in iris, with its disks and settings.
The choice is under General in the machine's settings, in all four apps.
Origami says why when an engine can't run a machine.

Breaking:
- Machine files: a machine is now two files, `machine.toml` for what it is and
  `host.toml` for where its disks are and how it runs. An older Origami can't
  open a machine once it has been split. Migration: none for most machines,
  which are split at the first change.
- Machine upgrade: some machines made with 0.8.2 don't start until they are
  upgraded. Migration: click Upgrade on the machine in the app, or run
  `origami config upgrade`. To be able to go back to 0.8.2, copy the machine
  before you upgrade it: on a computer, choose Show in Finder, Show in Explorer
  or Show in Files and copy its folder while it is powered off; on Android, use
  Export in 0.8.2 before updating (or before changing a machine that doesn't
  show Needs upgrade).
- Origin 200: the upgrade can't be undone. Migration: copy the machine before
  upgrading if you may want to go back to 0.8.2.
- O2: the clock now keeps real time instead of running two to four times fast.
  Migration: set the date once, as root, on an O2 made with an earlier version.

Features:
- Engine switching: `origami run --engine` and `config set --engine` run a
  machine on QEMU or iris with its disks and NVRAM; `origami info` says why an
  engine cannot run it.
- External iris: `origami run --engine iris --iris BIN` uses BIN in place of
  the built-in iris and offers what BIN reports it can build. One that cannot
  say runs with a warning; one too old to take a list of devices is refused, as
  is a machine with a feature iris would leave out.
- Product creation: `origami create DIR --product origin200` accepts chosen
  processors, memory and graphics rather than fixed presets, and lists valid
  choices on an invalid one.
- Modules: `origami create --product origin3400 --module 001c10=c-brick:4 ...`
  and `origami config modules` configure bricks, node boards and cables on a
  stopped Origin or Onyx; `origami info` reports whether SGI sold the machine
  as configured.
- Disk overlays: `origami drive fold` writes guest changes from an `--overlay`
  disk into a new image readable by both engines. In the app, Copy the disks
  and move… folds and switches engines, and Copy the disks… brings an external
  iris's writes to the active engine.
- O2: moves between QEMU and iris with its flash, NVRAM and clock;
  `origami config set --processor` changes an O2's processor (both engines
  build `r12000-400mhz-2mb`; a new O2 uses an R10000).
- Networking: `origami net set --mac` changes the MAC address of a stopped
  machine, and a start refused because NVRAM holds another address names the
  command.
- Serial devices: `machine.toml` can record a tablet, a dongle or a tape deck
  on a serial line (neither engine runs them yet, so the machine opens but does
  not start).
- Partitioned Origin: each partition has its own console.
- Input: `input move --relative` moves the mouse by an offset and `input button`
  presses and releases a button separately; both work through `origami_input`.
- Serial automation: `serial wait` accepts multiple patterns, reports which
  matched first, and exits 3 on timeout or 4 when the machine ends (both used
  to exit 1).
- Stopping: `origami stop --halt` halts IRIX, waits for power-off and exits 0;
  an `--ephemeral` machine reports a clean halt as one.
- Debugging: `origami debug gdb` attaches to a running machine started without
  `--gdb`; `debug status`, `pause`, `resume`, `regs`, `mem` and `hang` work on
  the built-in iris, and `debug tlb` works on a separate iris.
- Instruction counting: `run --icount off` (and `info --command --icount`) runs
  without icount and enables `timer-cpu-time` on O2; `--icount N` is refused
  when the machine does not list that shift.

Changed:
- Runtime: this release uses QEMU sgi-origami 11.1.90-20.
- Indy: `hinv` now reports `"IndyCam not connected"` instead of an attached
  camera when none is configured.
- O2: a new O2 starts with QEMU's own board inputs (`password-clear-input` 0
  instead of 1); existing machines keep theirs.
- Module layout: a non-standard arrangement such as an Origin 200 with
  GIGAchannel lists its modules and names its serial lines and `state/` files
  by them (`0/ioc3_b`); an upgrade renames both.
- Origin 3900: node boards with 12 or more Cx-bricks are numbered in brick
  order (QEMU 11.1.90-19 and older counted brick 10 before brick 2); an upgrade
  renames the flash files and `l1_nodeN` lines so each brick keeps its own.
- Config: `[qemu] extra-args` moves to `[engines.qemu] extra-args` in
  `host.toml`, and `[engine.private]` options move to `[engines.ID]`.

Fixes:
- Local channels: control, console, display and private-network channels now
  use private per-user Unix sockets on Linux, macOS and Android, and check peer
  ownership on Windows loopback.
- Disk storage: importing or running a compressed CHD on a nearly full disk
  now reports the space problem cleanly instead of failing with a vague error.
- macOS: quitting the app while a disk is saving no longer hangs on "Saving the
  disk", and force-quitting preserves completed changes.
- Large Origin: starting a large Origin with `--icount` no longer hangs before
  reaching the PROM.
- Ephemeral runs: `--ephemeral` runs in a shared home folder no longer delete
  another host's run files.
- Input: `origami input move` and `click X Y` report when the machine's pointer
  cannot be positioned instead of reporting the move as sent.
- QEMU probing: killing Origami while it probes QEMU no longer leaves that QEMU
  process running.
- Concurrent edits: starting a machine changed mid-start is refused instead of
  proceeding with stale settings; starting or editing a stopped machine no
  longer fails because another command was inspecting it.
- Console: `origami console` reliably reports when another client holds the
  console right after connecting.
- SCSI drives: disks and CDs spill onto the next SCSI bus when the first is
  full, and a CD changed on another bus stays there; iris refuses drives with
  custom vendor, product or serial instead of ignoring them.
- Status: `origami ps` lists a busy machine, and `origami info` reports
  `stopping` instead of `running: foreground or starting` while a finished
  machine is releasing its lock.
- Graphics: new Tezro and Onyx 350 machines created by product include graphics,
  and `create` reports when a machine has none.
- Altix 3000: the L1 console starts automatically without waiting for Ctrl-D.
- Board inputs: per-board inputs such as Prism's `l1-type-code` reach QEMU.
- Built-in iris: validation errors name the machine's own part (such as
  `drive/disk1`) before start, `origami logs --stream serial` writes a serial
  log, and the built-in iris uses the machine's configured subnet (`10.98.0.0/24`
  default) instead of `192.168.0.0/24`.
- Busy runners: installs and machine commands (`reset`, `pause`, `status`,
  `console`, iris `stop`) wait 30 seconds for a busy runner instead of failing
  after 2 seconds.
- Import: exporting and re-importing a machine with an `overlay` raw or qcow2
  disk succeeds instead of blaming the disk format.
- `config upgrade`: removes `timer-cpu-time` when QEMU no longer accepts it,
  and refusals over that setting point to `config upgrade`.
- O2: new machines start with the right date; `origami run` opens a display
  window; Windows NT Setup no longer stops with STOP 0x2E and PROM `setenv`
  writes persist under host load; Flint 5.5 no longer stops the machine on
  first draw.
- Audio and video: DM8 sound no longer drops chunks under brief host load;
  Tezro with DM3 no longer hangs at "Discovering local IO"; Onyx2 DIVO live
  video preview shows a picture instead of staying black.
- Serial lines: Origin 200 and Origin 300 no longer go deaf after large serial
  pastes; Origin 300 IOC3 ports A and B and Origin/Onyx 3000 port A are exposed
  (remove any manual `--engine-arg` connection to those ports).
- Debugging: gdb and the monitor read kernel addresses while running instead of
  reporting unmapped memory.
- iris CLI: `run --ephemeral` discards guest writes and returns with `-d`
  (refused on Windows); foreground `run` exits when the machine stops;
  `--overlay` files live inside the machine directory except on Windows.
- Automation: `guest interact` and the MCP console keep output right after a
  match; concurrent commands see running `--ephemeral` machines; `guest boot`
  handles slow login windows, kernel messages over prompts, RAD4 Origin 200
  logins, missing `windowsystem` and headless displays with clear diagnostics;
  `guest exec`, `guest cp`, `run -d` and `disk info` report clearer errors and
  status.

## 0.8.2 - 2026-12-24

Fixes for stopping and installing on Windows, for the O2 and for ready-made
Indigo2 disks.

Changed:
- Audio input: a recording on a machine with RAD1 audio starts with 50 ms of
  silence, the cost of the fix for gaps below.

Fixes:
- Windows: cancelling or finishing an install no longer leaves the machine's
  console locked until Origami is closed.
- Windows: QEMU no longer hangs when a machine is stopped within a second or
  two of starting.
- Windows: a machine's network closes even if something connected to it has
  stopped reading.
- macOS: a request that is answered quickly no longer fails with "Invalid
  argument".
- Indigo2: New Machine lists the ready-made IRIX disk.
- O2: rebooting from IRIX reaches the PROM again. It stalled as IRIX went
  down, and the machine had to be reset.
- O2: a machine no longer stops with a QEMU crash when the guest changes the
  display timing while the screen is being redrawn.
- Audio input: recordings on machines with RAD1 audio no longer have runs of
  silence when your computer is busy.
- A guest reset straight after a machine starts is counted.

This release uses QEMU sgi-origami 11.1.90-17.

## 0.8.1 - 2026-12-23

GPU-accelerated graphics now has a switch in every app.

New:
- **GPU-accelerated graphics.** IMPACT, VPro and InfiniteReality boards can
  draw their 3D on your computer's GPU. Turn it on under Graphics in a
  machine's settings, on macOS, Linux, Windows and Android; it takes effect
  at the machine's next start. If the GPU cannot be used, the machine stops
  at start instead of drawing in software. The engine had this in 0.8.0,
  with no control in the apps.

Fixed:
- The mouse set to follow now works on every machine. On the Onyx2 the guest
  showed no pointer and the mouse did not reach it (QEMU sgi-origami
  11.1.90-16).

## 0.8.0 - 2026-12-20

Origami on Android, a single-window desktop app, and machines that sit
idle without burning your CPU.

New:
- **Origami on Android.** Run an Indy or an Octane2 on a 64-bit ARM phone or
  tablet (Android 11 or later). Get it from the release page or Origami's own
  F-Droid repository; see the
  [app guide](https://github.com/jamesbraid/origami/blob/main/docs/app.md#android).
  It is the same app as on the desktop: same core, same machines, same words.
  An Indy needs no PROM file.
- **One window.** Your machines live in a sidebar instead of tabs, and each
  machine has its own console.
- **Idle machines stay quiet.** An idle Origin, Onyx2, Octane, Fuel or Tezro
  parks its spare processors, using up to 92% less of your CPU.
- **Mute.** Silence a running machine without touching the guest. It is in
  the Machine menu on macOS and Linux, the Power menu on Windows and the
  guest menu on Android.
- **Better emulation** (QEMU sgi-origami 11.1.90-15). O2 3D is faster and
  more complete, Octane digital audio input works, the Onyx 350 has USB,
  the Fuel offers a VPro V10, and Origin 3000 and 3800 machines with
  hundreds of processors boot without stalling.

Changed:
- If the app's GPU device is lost, or the GPU cannot use a picture the
  emulator hands it, the machine keeps running: the app opens a new device or
  asks for another kind of picture. Both used to stop the machine. After
  three losses in a minute the app stops rebuilding and shows the cause.
- Android draws straight from the emulator's buffers with no copy, so the
  Copy display mode setting is gone. Reset, Power off and Detach drive ask
  first, in the desktop's words.

Also:
- Indy and Indigo2 install IRIX 6.2 and 5.3, and no longer offer 6.5.30.
- About copies component versions for bug reports; Diagnostics shows more.
- View menu: Linux's Fit, 1× and 2× are now Fit to window, Scale 1× and
  Scale 2×, and Windows's Scale 1x and Scale 2x use the × sign, as on macOS.
- macOS: Fit to window moves to Cmd+Option+9; Cmd+1 to 9 pick library rows.
- A machine that pauses because its disk is full says so in a notice, on
  every desktop.
- Notices stay up for 4 seconds on every platform, as on Windows. macOS
  kept them for 6 seconds, Linux for libadwaita's 5, and Android's error
  notices for about 10.
- Iris machines can have shared folders on the desktops. The runner refused
  them before.
- The bundled QEMU carries its complete licence texts in every build,
  Android included.

Fixed:
- New Machine defaulted to the Fuel instead of the Octane2.
- Install IRIX failed on the Indy and Indigo2.
- The Linux app could hang when stopping a machine that held the mouse.
- Linux Actual Size was blurred at 1.5 and 1.75 scaling.
- Octane SI: the Icon Catalog showed wrong colours after it moved.
- Linux and macOS: Cancel start did nothing while a slow start was running, and
  the machine came up anyway. It now cancels the start.
- A machine whose QEMU took more than two minutes to answer after starting,
  for example on a busy host, was killed as a failed start. A start now
  waits until QEMU answers or exits, or you cancel it, and Cancel stops a
  QEMU that is still starting.
- macOS and Windows: Start stayed enabled while the machine could not start, for
  example during a settings edit, and the start failed with a bare "busy"
  error. Start is now off, or the refusal gives the reason.
- Octane SI with host GPU drawing: after a guest reset that followed a
  resolution change, the picture kept the old size, and a viewer that joined
  before the first frame could wait for a picture that never came.
- Power off could wait forever, on Android and the desktops. The app sent
  QEMU's quit and hung up at once. QEMU drops a quit still queued when its
  client disconnects, and a quit sent while QEMU is busy, for example just
  after a start, is still queued. The machine's runner now sends the quit
  once, on its own connection to QEMU, and waits for the machine to stop.
- Indy and Indigo2: a running machine could end as if the guest had powered
  off when a guest reset, a monitor command or a debugger stopped its
  processor for a moment.
- Windows: messages that name a machine's folder, such as the share and
  install errors, showed a `\\?\C:\...` path, and a command copied from them
  carried it. They show `C:\...` now.

Known issues:
- GPU-accelerated graphics for IMPACT, VPro and InfiniteReality boards is in
  the engine but has no control in the apps yet. It comes in 0.8.1.
- Onyx2: with the mouse set to follow, the guest shows no pointer and the
  mouse does not reach it. Use Capture on click on the Onyx2 until 0.8.1.

## 0.7.1 - 2026-12-03

Fixes to the macOS sidebar, the empty library view, Linux window resizing and
Octane SI graphics. Bundles QEMU sgi-origami 11.1.90-5.

Fixes:
- macOS: the library sidebar opened 140 points wide in a new window, wrapping
  "New machine" onto two lines and cutting off longer machine names. It now
  opens at its normal width, at least 200 points.
- Linux: after a window resize that the window system was slow to start, the
  picture could stay short of the size the window asked for. The app now keeps
  watching the window until the resize has happened.
- macOS: the library's empty views show the Origami cube again, which 0.7.0
  dropped.
- Linux: the same for the empty library page.
- Onyx2: the machine could hang silently when IRIX rebooted while the host
  was busy.
- Octane with SI graphics: dragging an OpenGL window left stale pixels in
  its frame.
- Octane with SI graphics: an OpenGL window partly covered by another window
  drew over it. In IRIX's Icon Catalog, icons showed as black patches on top
  of a winterm above the catalog.

Known issue:
- Octane with SI graphics: after the Icon Catalog moves, its pane shows in
  the wrong colours until it redraws, for example on a tab switch. 0.7.0 had
  the same problem.

## 0.7.0 - 2026-11-27

Install IRIX from the app, ready-made disks, and a signed Windows
installer.

<img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.7.0/docs/images/app/macos-library.png" alt="Origami on macOS: a stopped Octane2 with its Memory, Model and System cards" width="400"> <img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.7.0/docs/images/app/windows-ready-disk.png" alt="New machine on Windows with the ready-made IRIX disk chosen" width="400"> <img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.7.0/docs/images/app/linux-running.png" alt="Origami on Linux with an Octane2 at the IRIX login screen" width="400">

- New:
  - Install IRIX assistant: guided on any machine, automatic on machines
    with a serial console.
  - Ready-made IRIX disks in New Machine, downloaded and checked.
  - Use your own disk images, copied or in place. The library shows the
    OS on each disk.
  - Bridged networking, and the machine ID and Ethernet address.
  - Shared folders show the commands to mount them in IRIX.
  - Choose the console's serial line, and upgrade older machines, from
    the app.
  - Signed Windows installer, app and CLI. The installer adds a Start
    menu entry and puts `origami` on PATH.
- Changed:
  - A redesigned window on every platform: plainer words, a calmer
    toolbar, clear state cards, and a guide that walks you through
    installing IRIX.
  - The install shows how far the machine has loaded the installer, and
    says why the media server stopped.
  - The picture fills the window and no longer jumps when you resize or
    bring a machine back to the main window.
- Fixed:
  - Stopping a machine, or `halt -p`, now reads as stopped, not as a
    crash or an error.
  - Windows machines losing their runner seconds after starting.

## 0.6.1 - 2026-11-19

More platforms, a signed Mac app and a smoother mouse. Bundles QEMU
11.1.90-3, which adds the O2.

- New:
  - Universal macOS app, signed and notarized:
    `brew install --cask jamesbraid/origami/origami`.
  - Windows on Arm and Linux on arm64 packages.
- Changed:
  - Follows mouse tracks the pointer closely, on QEMU and iris.
  - Sharper picture on HiDPI screens.
- Fixed:
  - The mouse stalling on the Octane2 and Origin.

## 0.6.0 - 2026-11-18

Origami is now a desktop app, with a native one for macOS, Windows and
Linux on the same core as the `origami` command. A second engine, iris,
runs the Indy, Indigo2 and Octane2 next to QEMU.

<img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.6.0/docs/images/app/macos-library.png" alt="Origami on macOS: the library and a stopped machine" width="400"> <img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.6.0/docs/images/app/windows-running.png" alt="Origami on Windows with a machine running" width="400"> <img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.6.0/docs/images/app/linux-running.png" alt="Origami on Linux with an Octane2 at its PROM menu" width="400">

- Breaking:
  - Run `origami upgrade` once on machines made by 0.5.1; 0.5.1 can't read
    the result. Origin 2000 and Onyx2 guests get a new host id, and
    `upgrade` says how to keep the old one.
  - Presets `tezro-vpro` and `onyx350-vpro` are now `tezro` and `onyx350`.
  - An Onyx 4 made by 0.5.1 has to be created again.
- New:
  - Native apps in GTK 4, SwiftUI (Apple Silicon) and WinUI 3: create,
    run, pause and configure machines, with a console and diagnostics.
  - Zero-copy display: the guest's screen reaches the GPU without a CPU
    copy, through Vulkan on Linux and Direct3D 12 on Windows.
  - A real terminal on Ghostty's library: colours, function keys, 5000
    lines of history, and Backspace that matches the guest.
  - iris (experimental): runs in its own process, so a crash stops only
    that machine. User networking only, no sound yet.
  - CPU load panel, measured on the host.
  - Sound through the host's audio.
  - QEMU reads CHD disk images, so one disk works on both engines.
  - Each machine gets its own serial number, host id and Ethernet address.
- Changed:
  - The apps say why a machine stopped: guest power-off, you, or a crash.
  - The library shows SGI product names. New Origin 200s get 256 MiB per
    node.
  - A second console on one machine no longer hangs.

## 0.5.1

Big iron graphics. The Onyx 3000 with its V-brick VPro V12 and the Onyx 3400
with G-brick InfiniteReality3 are presets, and the Onyx 3400 takes up to four
pipes, each with a two-head DG5-2 display. IRIX 6.5.30 reaches the 4Dwm
desktop on every pipe, and one pipe's two heads join into a 2560x1024 desktop.

    $ hinv -c graphics    # Onyx 3400, four pipes
    Graphics board: InfiniteReality3
    Graphics board: InfiniteReality3
    Graphics board: InfiniteReality3
    Graphics board: InfiniteReality3

<img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.5.1/docs/images/gallery/onyx3400-dual-head.png" alt="Onyx 3400 2560x1024 desktop across both DG5-2 heads" width="800">

<img src="https://raw.githubusercontent.com/jamesbraid/origami/main/docs/images/gallery/onyx3400-quad-pipe.png" alt="Onyx 3400 with four InfiniteReality3 pipes, one per quadrant" width="800">

<img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.5.1/docs/images/gallery/onyx3000-vpro-hinv.png" alt="Onyx 3000 VPro V12 desktop with hinv" width="400">

The [gallery](https://github.com/jamesbraid/origami/blob/v0.5.1/docs/gallery.md)
has a shot of each pipe and of the dual-head desktop.

- New:
  - Presets `onyx3000-vpro` and `onyx3400-infinite-reality`.
  - `create --graphics-pipes N` fits several pipes: 1 to 4 on the Onyx 3400
    and 1 to 2 on `onyx2-rack-infinite-reality`, whose second pipe gets the
    second node it needs.
  - A pipe's two heads join into one 2560x1024 desktop once `ircombine`
    stores the shipped `2@1280x1024_60` in the pipe's flash: the next start
    comes up that way. The usage guide has the command.
  - `run` shows every head of every pipe: a window for each head, or with
    `--display vnc` a VNC server for each on consecutive ports from
    `--vnc-port`.
- Changed:
  - Each InfiniteReality pipe keeps its flash in the machine's state as
    `SLOT-kona-flash.raw`. `origami upgrade` adds it to machines made
    before 0.5.1; without it QEMU refuses to start the machine.
- QEMU updated to 29ffcfb163. The Onyx 3000 boots without brick-type warnings from the PROM.

## 0.5.0

Big iron. The Origin 3200, 3400 and 3900 servers install and run IRIX
6.5.30, and any machine can now share a host folder with IRIX over NFS,
with no host NFS server or administrator rights.

    $ hinv            # Origin 3900
    16 700 MHZ IP35 Processors
    CPU: MIPS R16000 Processor Chip Revision: 3.0
    Main memory size: 8192 Mbytes
    ROUTER in Module 001c07/Slot 0: Revision 1: Active Ports [2,3,4,5,] (enabled)
    Integral SCSI controller 0: Version Fibre Channel QL2200, 33 MHz PCI
    Integral Fast Ethernet: ef0, version 1, module 001c07, pci 4

Every machine's `hinv` is in the [gallery](https://github.com/jamesbraid/origami/blob/v0.5.0/docs/gallery.md).

- New:
  - Presets `origin3200` (8 CPUs), `origin3400` (16 CPUs) and `origin3900`
    (16 R16000s). IRIX installs on the Origin 3200's Fibre Channel disk
    over its serial console, and the disk boots on the others.
  - `origami share DIR NAME HOSTDIR` serves a host folder to IRIX.
    Mount it with `mount 10.98.0.4:/NAME /mnt/NAME`.
  - `--mode private` with no install server running gives the guest its
    own network: `10.98.0.65` by DHCP, shares at `10.98.0.4`.
  - `network-set DIR --subnet 10.42.0.0/24` moves a machine's networks
    onto another private /24.
  - `install-init --release 6.5.22` installs IRIX 6.5.22, with MIPSpro
    and RAD4.
- Changed:
  - QEMU's user network is now `10.98.0.0/24`, the same as the private
    network: host `10.98.0.2`, DNS `10.98.0.3`, guest `10.98.0.65`. A
    machine that booted in user mode before may keep its old address
    once; run `rm /var/adm/proclaim.lease_info* /etc/resolv.conf` as root
    and restart it. Leave resolv.conf and IRIX's name service can start
    dead, failing every lookup until the next restart.
  - `/irix.cmds` installs every configured add-on, and
    `install-apply --addon` is gone.
  - Installs include the NFS client.
- Fixed:
  - An installed system is named after its machine directory, not IRIS.
  - After `network-set`, IRIX takes the new network's address.
  - Remote installs retry transient download errors instead of stopping.
- QEMU updated to cf2948f095. Instigator updated to 0.5.0.

## 0.4.1

Install IRIX on any graphics machine from its own console: the user guide
now walks through it with screenshots. This release also fixes what 0.4.0
left broken. Octane with SI shows its console, the Onyx 350 and Tezro
reach the network, and the VPro pointer is visible. VPro and
InfiniteReality are faster.

<img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.4.1/docs/images/gallery/onyx350-vpro-prom.png" alt="Onyx 350 PROM menu" width="400"> <img src="https://raw.githubusercontent.com/jamesbraid/origami/v0.4.1/docs/images/gallery/onyx2-infinite-reality-hinv.png" alt="Onyx2 InfiniteReality2 desktop with hinv" width="400">

Every machine is in the [gallery](https://github.com/jamesbraid/origami/blob/v0.4.1/docs/gallery.md).

- Fixed:
  - Octane and Octane2 with SI no longer start to a black screen.
  - An Origin 200 with IMPACT installs X and reaches the 4Dwm desktop.
  - The Onyx 350 and Tezro connect their onboard Ethernet.
  - A new Onyx 350 starts on its graphics console.
  - The VPro pointer shows in the PROM and in X.
  - VPro no longer draws lighter squares behind desktop icons.
  - `/irix.cmds` installs the machine's add-ons too, so an Origin 200
    with RAD4 gets its X server.
- Faster:
  - The VPro textport scrolls about 4x faster.
  - Fuel, Tezro and Onyx 350 keep normal guest speed under heavy GL.
  - InfiniteReality texture loads are about 11x faster.
- New:
  - `origami nvram DIR` reads and changes a stopped machine's PROM
    environment, such as `console` and `AutoLoad`.
  - `show-command` prints a QEMU command you can copy, edit and run, and
    `[qemu] extra-args` or `--qemu-arg` add your own options.
  - `origami machines` prints one table of the presets; `origami
    machines PRESET` shows the detail.
  - `install-check` probes remote media instead of downloading it.
  - `create` gives each machine a unique SGI MAC. Non-SGI MACs are
    refused.
- QEMU updated to 49b5ef3757.

## 0.4.0

SGI graphics arrive. Nine machines now boot IRIX to a working GL desktop
with their own graphics hardware: Octane with SI, Octane2, Fuel, Tezro and
Onyx 350 with VPro V12, Origin 2000 with SI, Onyx2 with InfiniteReality2 or
InfiniteReality3, and Origin 200 with RAD4. Pick one with a preset, or any
board QEMU models with `create --graphics`.

Machines created by 0.3.x must be upgraded once: `origami upgrade DIR`.
An Origin 2000 or Origin 200 with InfiniteReality is refused, because that
hardware is an Onyx2: create an Onyx2 instead.

- New presets: `octane2-vpro`, `origin2000-impact`,
  `onyx2-rack-infinite-reality`, `onyx350-vpro` and `tezro-vpro`.
  `fuel-1` now comes with its VPro V12.
- `origami machines` lists every graphics board each machine takes, and its
  known limits.
- New Origin 2000 and Onyx2 machines get 256 MiB per node, the smallest
  SGI shipped, instead of 64 MiB. Existing machines keep their size.
- QEMU updated to 4013f9f84f.

## 0.3.1

- An Origin 200 can take any of its processor modules:
  `create --processor ID` picks a 180 MHz R10000 with 1 MB (the default)
  or 2 MB cache, a 225 MHz R10000 or a 270 MHz R12000, and `origami
  machines` lists them. The two faster modules always hold two CPUs and
  allow up to 1792 MiB per node. The module is fixed when the machine is
  created. Existing machines keep the default module and need no upgrade.
- Piping output, as in `origami machines | head`, ends quietly instead of
  panicking.
- `origami --version` reports Instigator as v0.4.0. The 0.3.0 archives
  showed a pseudo-version for the same code.
- QEMU updated to 47542527ab.

## 0.3.0

Machines created by 0.2.x must be upgraded once: `origami upgrade DIR`.
Origin 200, Origin 2000 and Onyx2 machines gain a module controller NVRAM
file built from their PROMs, which the upgrade downloads or takes from
`--prom FILE` and `--io-prom FILE`. Flash, NVRAM, drives and network
settings are kept.

Install profiles are now `minimal` and `standard`; `base`, `desktop` and
`development` are gone. The MIPSpro compiler is an add-on:
`--profile standard` with `install-addon --name mipspro`.

Source checkouts: QEMU now comes from github.com/jamesbraid/qemu-sgi-origami.
Run `git submodule sync && git submodule update` once.

- Origin 200 presets are headless. The new `origin200-rad4` preset is the
  two-CPU Origin 200 with RAD4 graphics, and `install-init` adds the RAD4
  add-on for it.
- Add-ons install in a second `inst` pass after IRIX, and `install-apply`
  restarts the guest to its login prompt. `install-finish` is gone.
  Without `--addon`, `install-apply` installs every configured add-on.
- RAD4 keeps the driver's DMA on, which makes window drags and resizes
  several times faster. On an existing RAD4 install, set
  `rad4pci_no_dma = 0` in `/var/sysgen/master.d/rad4pci`, run `autoconfig`
  and reboot.
- Guided installs turn on DHCP and `AutoLoad`. A cold start boots straight
  to IRIX, which gets its address and its hostname (the machine directory's
  name) from user networking.
- `minimal` installs no longer stop at package conflicts.
- `network-set --mode tap` (Linux, Windows) and `--mode vmnet` (macOS, via
  socket_vmnet) put the guest on a host network.
- Origin 200 accepts more memory sizes, up to 1664 MiB per node.
- QEMU updated to 24b27ce. Instigator updated to v0.4.0.

## 0.2.1

- QEMU updated to fa81284.
- The CLI talks to QEMU through the qapi library instead of its own
  protocol code.

## 0.2.0

Machines created by 0.1.x must be upgraded once before use:
`origami upgrade DIR`. Origin 2000 and Onyx2 machines may need
`--io-prom FILE` if the IO PROM cannot be downloaded. PROM settings,
logs, drives and port forwards are kept, and the old files stay in place.

- The machine list now comes from the bundled QEMU, so the CLI and QEMU
  always agree on what each machine supports.
- QEMU now creates a new machine's flash, NVRAM and clock files.
- Each machine has one MAC address, used for its Ethernet.
- QEMU updated to 370fbb5.

## 0.1.2

- Fix PROM downloads, which failed for every machine in 0.1.1.

## 0.1.1

First public release.

- Portable archives for Linux, Windows and MacOS
- QEMU's libraries come from pinned vcpkg ports instead of the build host.

## 0.1.0

First preview, not published as a release.

- The `origami` CLI creates, runs and stops Origin 200, Origin 2000,
  Origin 300 and Onyx2 machines from presets. Fetches PROMs on demand.
- Tested with IRIX installing from scratch on an emulated Origin 200 with RAD4
  graphics.
