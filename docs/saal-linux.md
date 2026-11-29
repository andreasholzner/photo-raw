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
`~/Pictures`. Any other folder is under "Computer" → drive `Z:`, which is the Linux root `/`.

### Removing it

```sh
rm -rf ~/.wine-saal ~/.local/share/applications/wine/Programs/Saal*
```

## Sources

- [Saal Digital software download (Linux / Adobe AIR note)](https://www.saal-digital.eu/software-download/download/)
