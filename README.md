# FilmLoft

<p align="center">
  <img src="public/app-icon.png" width="96" height="96" alt="FilmLoft app icon">
</p>

<h1 align="center">FilmLoft</h1>
<p align="center"><strong>影阁 FilmLoft</strong></p>
<p align="center">A cinematic local media library for personal films and shows on Windows.</p>
<p align="center"><strong>Current version: v0.1.0</strong></p>

<p align="center">
  English | <a href="README.zh-CN.md">中文</a>
</p>

FilmLoft turns folders of local video files into a polished media library. It scans your own media folders, groups films and series, enriches them with metadata and artwork, remembers watching progress, and opens playback in the external player you prefer.

FilmLoft is not a streaming service. Your videos stay where they are on your computer.

## What FilmLoft Does

FilmLoft is designed for people who keep movies, shows, anime, documentaries, or recorded videos on local drives and want a browsing experience that feels closer to a modern media library.

It can:

- scan one or more local media folders;
- identify movies, series, seasons, episodes, and multi-version files;
- group related files into clean library entries;
- fetch posters, backdrops, ratings, years, genres, countries, and summaries;
- cache artwork locally so repeat launches feel fast;
- prioritize in-progress titles and move completed titles out of the way;
- open local files through PotPlayer, VLC, or a custom player path;
- let you manually correct metadata when an automatic match is wrong.

## Key Features

**Local-first library**  
FilmLoft builds a local database from your own folders. It does not move, rename, or upload your video files.

**Automatic organization**  
Movies and series are grouped into browsable entries. Episodes can be shown under their season, and multiple versions of the same film can be kept together instead of appearing as unrelated items.

**Metadata and artwork**  
FilmLoft can enrich titles with online metadata and artwork. Posters and backdrops are saved in a local cache, which keeps the library responsive after the first lookup.

**Continue watching**  
Items you are watching are shown first. Completed items are moved behind active and unwatched items, so the home view stays focused on what you are likely to resume.

**Manual correction**  
Automatic matching is useful but not perfect. If a title is matched to the wrong movie or show, you can review candidates, apply a better result, cache artwork, or edit local details manually.

**External player workflow**  
FilmLoft launches playback through an external Windows player. PotPlayer is recommended, VLC is supported, and a custom player path can be configured in Settings.

## Download

Go to the [latest GitHub Release](../../releases/latest) and choose the package that matches your Windows system.

| Package | Recommended use |
| --- | --- |
| `FilmLoft_0.1.0_windows_x64_setup-YYYYMMDD.exe` | Recommended for most modern 64-bit Windows PCs. |
| `FilmLoft_0.1.0_windows_x86_setup-YYYYMMDD.exe` | Use only if you need a 32-bit Windows build. |
| `FilmLoft_0.1.0_source_YYYYMMDD.zip` | Source package for the release, in zip format. |
| `FilmLoft_0.1.0_source_YYYYMMDD.tar.gz` | Source package for the release, in tar.gz format. |

Windows may show a SmartScreen warning because FilmLoft is not code-signed yet. Only install files downloaded from this repository's GitHub Releases page.

## Quick Start

1. Download the Windows installer for your system.
2. Run the installer.
3. Choose whether to install a supported player during setup, or select **Do not install a player; configure it later in the app**.
4. Open FilmLoft.
5. Add one or more folders that contain your local video files.
6. Wait for FilmLoft to scan files and build the local media library.
7. Let metadata and artwork finish in the background.
8. Open a title, review its details, and start playback.

The first scan can take longer when you add a large library. Later launches reuse the local database and artwork cache.

## Library Behavior

FilmLoft tries to keep the home view useful without requiring manual sorting.

- Titles currently being watched are shown first.
- Recently active in-progress titles are prioritized.
- Completed titles are moved toward the end.
- Completed titles are sorted by name.
- Unwatched items can appear between active and completed items, giving the library some freshness between launches.
- A series can show seasons and episodes when the files contain enough structure.
- A single-season show may be displayed without unnecessary season labels when that is the cleaner presentation.

The goal is to make the library feel stable where it matters, while avoiding a static wall of the same unwatched items every time the app opens.

## Player Setup

FilmLoft does not bundle a video player inside the app. It launches files through the player installed on your Windows system.

Supported workflows:

- install or use PotPlayer;
- install or use VLC;
- configure a custom executable path in Settings;
- skip player installation during setup and configure playback later.

If no player is configured, FilmLoft can still scan, organize, and enrich your library. Playback requires a player path before files can be launched.

## Metadata And Artwork

FilmLoft can use a bundled metadata proxy for lookups, so ordinary users do not need to manage third-party API keys. The app may use metadata sources such as TMDB and Bangumi depending on the media type and available results.

Metadata lookup may send search information such as:

- title;
- year;
- media type;
- season or episode hints;
- folder-derived search terms.

FilmLoft does not upload your video files.

When a match is wrong, open the title detail page and review available candidates. You can apply another result, cache a different artwork image, or manually edit the local metadata.

## Privacy And Local Storage

FilmLoft is built around local ownership of your media library.

- Your video files stay in their original folders.
- The app database is stored locally under Windows AppData.
- Posters and backdrops are cached locally under Windows AppData.
- Metadata lookups may send search terms and media hints to the configured metadata service.
- FilmLoft does not upload media files.

If you uninstall FilmLoft, the uninstaller removes the installed application files. Local AppData can be removed separately if you want to clear the database and artwork cache.

## Troubleshooting

**Windows says the app is unknown.**  
FilmLoft is not code-signed yet, so SmartScreen may warn before installation. Confirm that the installer came from this repository's GitHub Releases page.

**The installer icon looks old in File Explorer.**  
Windows Explorer caches icons for files with the same or similar names. Release installers use date-stamped names to reduce this, but Explorer may still need a refresh.

**Playback does not start.**  
Open Settings and confirm that PotPlayer, VLC, or a custom player path is configured correctly.

**A title matched the wrong movie or show.**  
Open the title detail page, review candidate matches, and apply the correct result. You can also edit local metadata manually.

**Artwork is missing or slow on first use.**  
Artwork is downloaded and cached after matching. Large libraries or slow networks can take longer during the first enrichment pass.

## Build From Source

Requirements:

- Windows;
- Node.js and npm;
- Rust stable;
- Visual Studio Build Tools with MSVC;
- Tauri prerequisites.

Install dependencies:

```powershell
npm install
```

Run the app in development:

```powershell
npm run dev
```

Build the frontend:

```powershell
npm run build
```

Build release installers:

```powershell
npm run build:release:x64
npm run build:release:x86
npm run build:release:all
```

Create source packages:

```powershell
npm run package:source
```

## License

FilmLoft is released under the [MIT License](LICENSE).
