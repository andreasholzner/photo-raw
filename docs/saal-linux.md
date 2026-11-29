# Saal Design Software on Linux (Wine)

Whether the Saal Digital photo book software runs on Manjaro with Wine, so the Windows VM is no
longer needed for photo books.

## Findings (2026-11-29)

**Short answer:** the Windows version installs and runs under Wine without any tweaks. Ordering is
untested.

- Saal offers no Linux version. Its download page says the software is an Adobe AIR application
  and Adobe doesn't support Linux; Linux users are pointed to the web upload.
- The Windows installer (`SaalDesignSoftware4.7.exe`, Inno Setup, 30 MB) bundles its own AIR
  runtime, so the missing Linux AIR doesn't matter under Wine.
- No reports found either way: the only WineHQ forum thread (Saal Design Italy 4.0, Wine 7.7)
  couldn't be read, and CodeWeavers only lists an old macOS test of version 3.79.

**Tested** with Saal Design Software 4.7.386, Wine 10.0 (Ubuntu 26.04 package), a fresh 64-bit
prefix, on a virtual display (Xvfb + openbox):

| Step | Result |
|---|---|
| Silent install | ✅ |
| Start, product catalogue loaded from Saal's servers | ✅ |
| Product pages (Fotobuch Hardcover 28×28, cover options, page count) | ✅ |
| Book editor (blank template): layouts, page strip, rulers | ✅ |
| File browser: thumbnails from the Pictures folder | ✅ |
| Drag and drop a photo onto the cover | ✅ |
| Save the project locally | ✅ |
| Add to cart, render print data, upload, order | not tested |
| Large project (70 pages, hundreds of full-size photos) | not tested |
| Opening projects made on Windows | not tested |

Without a window manager the window drew wrongly (cut off, then black after a resize). With one
it was fine, so on a normal desktop that shouldn't matter.

Not tested because it would upload photos to Saal: adding to the cart. This is the step most
likely to break, since the app renders the print files and uploads them there.

## Instructions for Manjaro (best effort)

### 1. Install Wine

```sh
sudo pacman -S wine
```

If pacman doesn't find it, enable the `[multilib]` repository in `/etc/pacman.conf` (Manjaro
enables it by default) and run `sudo pacman -Syu` first.

### 2. Download the installer

The download button on saal-digital.de builds its link with JavaScript. For Windows it is:

```sh
curl -LO https://photoservice.cloud/Clients/SaalDesignSoftware4.7.exe
```

The version in the file name changes with updates. If the link stops working, use the website's
"Software Windows" button in a browser.

### 3. Install in its own Wine prefix

A separate prefix keeps it apart from other Windows programs and is easy to remove:

```sh
WINEPREFIX=~/.wine-saal wine SaalDesignSoftware4.7.exe
```

Click through the installer. It starts the app at the end.

### 4. Start it

Wine adds a menu entry (Wine → Programs) on install. From a terminal:

```sh
WINEPREFIX=~/.wine-saal wine "C:\\Program Files\\SaalDesignSoftware\\SaalDesignSoftware.exe"
```

### 5. Photos

In the app's "Dateisystem" tab, "Bilder" is the prefix's Pictures folder. Wine usually links it to
`~/Pictures`. Any other folder is under "Computer" → drive `Z:`, which is the Linux root `/`. For
example, the darktable exports are under `Z:\home\<user>\photo-edits\…`.

### 6. Before giving up the Windows VM

1. Make a small book (the minimum page count) from a few photos and order it from the Wine
   version. Compare the print with an earlier book from Windows.
2. Try a large project to see whether memory and speed are fine.
3. Check whether projects from the VM can be taken over. Locally saved projects are in
   `%APPDATA%\SaalDesignSoftware\Local Store\projects\` (`.sswpm` files) on Windows and in
   `~/.wine-saal/drive_c/users/<user>/AppData/Roaming/SaalDesignSoftware/Local Store/projects/`
   under Wine. Projects refer to their photos by Windows paths, so photos probably need to be
   found again. Alternatively, save the project online ("Online speichern") in the VM and open it
   in the Wine version.

### Removing it

```sh
rm -rf ~/.wine-saal ~/.local/share/applications/wine/Programs/Saal*
```

## Sources

- [Saal Digital software download (Linux / Adobe AIR note)](https://www.saal-digital.eu/software-download/download/)
- [WineHQ forum: Software Saal Design Italy](https://forum.winehq.org/viewtopic.php?t=36485)
- [CodeWeavers compatibility entry: Saal Digital 3.79](https://www.codeweavers.com/compatibility/crossover/saal-digital-379511930)
