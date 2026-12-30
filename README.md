# Origami

[![functional tests](https://github.com/irixfans/origami/actions/workflows/functional.yml/badge.svg?branch=main)](https://github.com/irixfans/origami/actions/workflows/functional.yml)

Origami runs emulated Silicon Graphics (SGI) computers on Linux, macOS, Windows
and Android: IRIX, SGI's Unix, on its MIPS workstations and servers, Linux on
the Altix, and Windows on the Visual Workstations. You don't need SGI hardware.

It is experimental. QEMU runs most machines and iris, a second emulator, runs
the rest. Vibe coded paper silicon.

Inspired by [Iris](https://github.com/techomancer/iris), and nostalgia for the
SGI systems I cut my teeth on. This became an adventure in burning tokens.
Somehow, IRIX boots.

**[Download Origami](#download)** for Windows, Mac, Linux or Android.

* [A website also stuck in the late ’90s](https://origami.irix.fans) ·
* [The app](docs/app.md) ·
* [Command-line guide](docs/usage.md) ·
* [Gallery](docs/gallery.md) ·
* [Contributing](.github/CONTRIBUTING.md)

## Machines

My personal SGI era is the post-Indy, Origin/Octane/Onyx systems. So that's what I built.

- **SN0:** Origin 200, Origin 2000, Onyx2.
- **SN1:** Origin 300, Origin 3200, 3400 and 3900, Onyx 3000 and 3400, Onyx 350, Fuel, Tezro.
- **Other:** Octane / Octane2, O2, IRIS Indigo.
- **On iris only:** Indy, Indigo2.
- **Itanium, running Linux:** Altix 330, Altix 350, Altix 450, Altix 4700, Altix 3300, Altix 3700 Bx2, Prism.
- **x86, running Windows:** Visual Workstation 320, Visual Workstation 540.

| Hardware | Emulated bits |
|---|---|
| Configurations | Deskside, rack and GIGAchannel; SMP, multiple nodes and NUMA |
| CPUs | R4400, R4600, R5000, R10000, R12000, R14000, R16000, Itanium 2, Pentium II and Pentium III |
| Graphics | PsiTech RAD1 / RAD4, IMPACT / SI (MGRAS), InfiniteReality (Kona), VPro (Odyssey) |
| Interconnect | Hub, Bedrock, Crossbow, Bridge, XBridge, routers and CrayLink |
| I/O boards | BaseIO, BaseIO-G / MediaIO, IO-8, MENET, MSCSI, PCI carriers and shoehorns |
| Storage | QLogic ISP1040 / ISP12160 SCSI controllers, disks, CD-ROMs and tapes |
| Networking | IOC3 Ethernet, Tigon, BCM570x and Neterion Xframe adapters |
| Peripherals | Serial ports, PS/2 or USB keyboard and mouse, OHCI USB, RAD1 audio |
| Housekeeping | ELSC, module management, L1, flash, EEPROMs and clocks |

![IRIX desktop with hinv on an emulated two-node Origin 200](docs/images/origin200-hinv.png)

*Origin 200, two chassis, four CPUs. An expensive way to run `hinv`.*

![IRIX desktop running an Inventor 3D demo on emulated SI graphics](docs/images/si-desktop-3d.png)

*Origin 2000 with SI graphics. Some polygons escaped the serial console.*


## What's in here

The Rust `origami` CLI manages machines, disks, consoles and network installs.
QEMU and iris do the emulation. [Instigator](https://github.com/jamesbraid/instigator)
serves the installation media.

The CLI has fewer presets than QEMU has configurations. The
[user guide](docs/usage.md) covers the built in options, and the
[QEMU machine reference](https://github.com/irixfans/qemu-sgi-origami/blob/sgi-origami/docs/system/mips/sgi/index.rst) covers the rest.

Some combinations boot to a desktop.  Others are an opportunity to stare at a
serial console. This is a vibe coded experimental playground. Expect broken
things and frequent changes.

## Download

These are preview builds. Download one file from the
[latest release](https://github.com/irixfans/origami/releases/latest), with
its version number in place of `VERSION`:

| You have | It needs | Download |
|---|---|---|
| Windows PC, Intel or AMD | Windows 10 (1809) or 11 | `origami-VERSION-windows-x86_64-setup.exe` |
| Windows PC, Arm | Windows 11 | `origami-VERSION-windows-arm64-setup.exe` |
| Mac, Apple silicon or Intel | macOS 15 or newer | `origami-VERSION-macos-universal.zip` |
| Linux, x86-64 | Ubuntu 24.04 (the app opens there), or another with glibc 2.39 or newer, GTK 4, libadwaita and the PulseAudio, ALSA and udev libraries | `origami-VERSION-linux-x86_64.tar.gz` |
| Linux, arm64 | the same | `origami-VERSION-linux-arm64.tar.gz` |
| Phone or tablet, 64-bit Arm | Android 11 or newer, with Vulkan 1.1 | `origami-VERSION-android-arm64.apk` |

The Windows installer adds a Start menu entry and puts `origami` on your PATH.
On Linux, unpack the archive, open a terminal in the extracted folder and run
`./bin/origami-gtk`. The `origami-cli-` files are the command line alone; you
don't need them with the app.

On Ubuntu, first run `sudo apt install librsvg2-common`, or some icons are
broken.

Most Windows PCs are Intel or AMD. To check, open Settings, System, About and
read "System type".

On a Mac, open the .zip and drag Origami into Applications. On Android, open the
downloaded file in Files; Android asks you to allow installing from that app the
first time.

### Your first machine

1. Open Origami and choose **New machine**.
2. Choose a machine, then **Ready-made IRIX disk**. Not every machine has one.
3. Press **Create**. The machine's page says how to sign in. Note it now, because
   it's hidden while the machine runs.
4. Press **Start**. At the IRIX sign-in screen, sign in.

For some of the disks offered for an Origin 200 or 2000, the machine's page doesn't
say how to sign in. On the other ready-made IRIX
disks, sign in as `root`; there is no password.

A first start can take many minutes. We have seen 7 on a Linux computer. It can
take a long time on a phone.

You don't need to bring firmware: Origami downloads it. A ready-made disk is a
download of about 200 MB to 1.8 GB. Origami keeps it and gives the machine its
own copy, so allow twice the download in disk space, plus what you add later.
On Linux, macOS and Windows the app asks before starting a machine that needs
more memory than is free. You can also use your own disk image, or install IRIX
on a computer. [The app guide](docs/app.md) covers the first start, and the
[command-line guide](docs/usage.md) the `origami` command.

The Android app runs the machines that fit the device's memory, except those
built from modules, such as an Origin 3400, which need a computer ([the Android
guide](docs/app.md#android)).

On Android, add Origami's F-Droid repository to F-Droid: `https://irixfans.github.io/origami/fdroid/repo`, index fingerprint `2EE4D65E43A8D2E5A0A0A67AD55EC603CB8A7FD705ECFE9A439A110B8A6191D8`.

On macOS, install with [Homebrew](https://brew.sh): `brew install --cask irixfans/origami/origami` for the app, or `brew install irixfans/origami/origami-cli` for the command-line tool ([the tap](https://github.com/irixfans/homebrew-origami)).

## Developing

Have fun vibing away...

Nightly, when main has moved: a built archive boots a published IRIX 6.5.30 Origin 200 on Linux, macOS and Windows and checks login, `hinv`, networking, NFS, a CD-ROM and a clean halt ([the systems](tests/data/systems.toml), [the checks](tests/functional/checks.rs)).

Build steps, prerequisites and packaging are in
[Developing Origami](dev/development.md). To drive a guest from scripts or an agent,
see [Automating Origami](docs/automation.md), and to look inside a running one,
[Debugging Guests and Emulators](docs/debugging.md).

Machine models pass IRIX online diags as well as offline field diags where they exist.

## License

[BSD 3-Clause](LICENSE) for the frontend and all my modifications. QEMU and
bundled dependencies retain their own licenses.

## Authors

James Braid (let's be real, it was Claude & Codex all the way down)

## Credits

Thanks to -

 * [jrra.zone](https://jrra.zone/sgi/) for the fantastic archive of SGI software
 * @suigintoulain for the [RAD4 software](https://mirror.rqsall.com/misc/sgi/psitech/) 
 * Miod Vallat for [porting OpenBSD](http://miod.online.fr/software/openbsd/stories/sgiall.html) to SGI systems, fantastic reference
 * SGI and the Linux-MIPS project
 * Many more... standing on the shoulders of giants.
