<div align="center">

# 📸 Project Gallery One

**A self-hosted, Google Photos-style gallery for your local photo and video library.**

Built with Rust + Axum + WebView2 · Native ONNX AI (YuNet, SFace, CLIP) · Zero Cloud Dependencies

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](https://www.rust-lang.org/)
[![ONNX Runtime](https://img.shields.io/badge/ONNX_Runtime-2.0-blue.svg)](https://onnxruntime.ai/)

</div>

---

## 🚀 Recent Updates

### December 2026 — Native Rust v2.0.0, Design Overhaul & Cleanup
- **Native Rust v2.0.0 Rewrite** — Replaced the Python backend with a native **Axum + MiniJinja + WebView2 (Tao/Wry) + ONNX Runtime (`ort`)** desktop application (`v2.0.0`), archiving the Python edition on the `python-legacy` branch. Added single-instance window focus checks, saved window geometry (`window_state.json`), native folder picking (`rfd`), 30-day automatic trash expiry into the OS Recycle Bin (`trash`), `--headless` / `--port` CLI options, and `compile_exe.bat` (`Project Gallery One.exe` + `DirectML.dll`).
- **Craft Visual Design System & 15 Themes** — Rebuilt UI tokens around OKLCH semantic variables, fluid `clamp()` typography, `tabular-nums`, middle path truncation, collapsible `<details>` disclosure panels, and a clickable **Project Gallery One** header brand. Expanded **Appearance & Display** to **15 selectable themes** (including **Japanese Swiss**, **Space Age**, **Neo-Swiss**, and **Ethereal**) and synced **Statistics** donut chart colors to theme tokens.
- **Rewind Feature Removed** — Completely removed the legacy Rewind tab, recap templates, scripts, and API routes to streamline navigation around Home Memories and active library views.
- **Smarter Welcome Hero & Memories Filtering** — Replaced dramatic hero quotes with clean context-aware location/year subtitles, hid missing location tags and placeholder/epoch dates (`< 1995` or `> 2100`), excluded archived media from all Memories endpoints and cards, and added **Hero Image Overrides** (whitelist/blacklist pickers) in Settings.
- **Archive Filters, Clipboard Copy, Map Reveal & Auto-Updater** — Added Archive category tabs (`All archived`, `Screenshots`, `Videos`, `Downloads & saved`, `Documents`), **Copy photo** clipboard support, a **Dot Matrix Map Reveal** transition for Leaflet maps, predictive grid layout skeletons, and one-click/startup GitHub updates (`git pull` in `Start Project Gallery One.bat` and **Settings → App updates**, safely skipped when running standalone without `.git`).

### October 2026 — ONNX, WAL & FTS5 Foundation
- **ONNX & Semantic Search Transition** — Dropped PyTorch in favor of lightweight **ONNX Runtime** models (YuNet, SFace, CLIP ViT-B/32) with batched inference and automatic idle unloading after 300s.
- **Database Architecture Overhaul** — Moved dense embeddings into sidecar tables (`photo_embeddings`, `face_embeddings`), enabled SQLite **WAL** mode with `r2d2` connection pooling, added foreign-key cascades/triggers, and integrated **FTS5** full-text indexing.

---

## ✨ Features

### 🖼️ Photo & Video Management
- **Unified Timeline** — Browse your entire photo & video library in a single, scrollable grid sorted by date
- **Multi-Format Support** — JPG, JPEG, PNG, HEIC/HEIF, WEBP, BMP, TIFF, MP4, MOV, M4V, HEVC, AVI, MKV, WEBM, and WMV/FLV (with bundled `ffmpeg`/`ffprobe` decoding for HEIC & video inspection)
- **Favorites** — Star your best photos from the lightbox or view them in the Favorites tab
- **Archive & Category Filters** — Hide items from your main timeline without deleting them, with quick tabs for **All archived**, **Screenshots**, **Videos**, **Downloads & saved**, and **Documents**
- **Trash & Recovery** — Soft-delete with restore support, manual purge, and automatic OS Recycle Bin cleanup for items older than 30 days on startup
- **Bulk Operations & Clipboard Copy** — Shift-click range selection or multi-select photos to copy to clipboard, archive, move to trash, rescan metadata, or add to virtual albums at once
- **Date Mismatch Repair & Inline Metadata** — Detects filename vs. EXIF date mismatches and writes fixes back to disk & DB, alongside inline date, filename, and location editors
- **Duplicate Detection** — Finds duplicate files via perceptual hashing (`dHash` & file hashes) and lets you resolve them in a side-by-side comparison view
- **Selective ZIP Backup & Restore** — WAL-safe SQLite snapshot export and granular selective restore (metadata, albums, people/face names, face crops, thumbnails, and hero AI cache)

### 🔍 Search & Filtering
- **Natural-Language Semantic Search (CLIP)** — Toggle **Smart semantic search** in Settings to query visuals conceptually alongside FTS5 full-text and fuzzy matching, separating strict hits from **Similar / Fuzzy Matches**
- **Instant Keyboard Search (`Ctrl+K` / `Cmd+K`)** — Jump straight to the search bar from anywhere and browse keyboard-navigable suggestions (`↑`/`↓`/`Home`/`End`) plus top People quick-picks
- **Advanced Stackable Filters** — Combine people, places, albums, media types, dates, map bounds, and Win11-style media type/sort dropdowns cleanly
- **Date Navigation** — Scroll-linked date badge and interactive timeline scrubber track your position while browsing
- **Sort Options** — Sort ascending or descending by date taken, file size, filename, or file type

### 🎨 Appearance & Customization
- **15 Live Themes** — Switch themes in Settings across dark, light, ocean, and curated tri-color designer presets (**Japanese Swiss**, **Space Age**, **Neo-Swiss**, **Ethereal**) synced cleanly with chart tokens
- **Adaptive Grid & Sidebar** — Toggle **Compact Sidebar**, adjust grid thumbnail zoom (`120px`–`320px`), switch between justified rows and **Square Grid** tiles, and click **Project Gallery One** in the header to return Home
- **Accessibility & Craft Polish** — Fluid `clamp()` typography, `tabular-nums` alignment, collapsible Settings disclosure panels, OS `prefers-reduced-motion` / `prefers-reduced-transparency` / `prefers-contrast` support, plus manual animation toggles

### 🧑‍🤝‍🧑 People & Face Recognition
- **AI Face Detection** — Automatic face detection using OpenCV's YuNet ONNX model
- **Face Recognition & Clustering** — Generates 128-dimensional face embeddings with SFace for automatic grouping of the same person across photos
- **Name Tagging** — Assign names to detected people; the AI learns to cluster similar faces together
- **Manual Face Tagging** — Draw a box on any photo to manually tag a face the AI missed
- **Video Face Detection** — Extract faces from video keyframes
- **People Merge** — Merge duplicate person entries when the AI creates separate clusters for the same person
- **Cover Face Selection** — Choose which photo represents each person in the People grid
- **Training Pairs** — View face similarity pairs to evaluate and fine-tune clustering accuracy

### 🗺️ Places & Maps
- **Automatic Geocoding** — Reads GPS coordinates from EXIF data and reverse-geocodes them into human-readable place names
- **Smart Location Grouping** — Clusters nearby GPS coordinates into logical place groups with configurable thresholds
- **Interactive Map** — View photo locations on a Leaflet.js-powered map with clickable markers
- **Place Cards** — Browse places as visual cards with AI-prioritized scenic thumbnails
- **Map Data View** — See all geotagged photos plotted on a single world map

### 📁 Albums
- **Custom Albums** — Create, rename, and delete albums
- **Add/Remove Photos** — Add single or multiple photos to any album
- **Album Covers** — Set a custom cover photo for each album
- **Album Detail View** — Browse photos within an album in a dedicated grid

### 🧠 AI & Scene Classification
- **CLIP Scene, Tag & Hero Evaluation** — **CLIP ViT-B/32** indexes 512-D embeddings for semantic search, assigns up to 80 descriptive object/scene tags, and scores 23 hero curation prompts (`HERO_PROMPTS`, filtering out photos with people)
- **Aesthetic & Sharpness Filtering** — In-memory luminance mean (`40..=230`), contrast (`std >= 30.0`), and 4-neighbor **Laplacian variance** (`>= 150.0`) reject blurry, dark, or flat hero candidates
- **Hero Image Overrides** — Manually whitelist or blacklist specific library photos for the Home hero banner directly in **Settings → AI & faces**
- **Smart Caching & Idle Unloading** — Hero evaluations cache to disk JSON for instant lookups, and CLIP automatically unloads from memory after 300s of inactivity

### 🎞️ Memories
- **Welcome Hero Slideshow** — Crossfading hero banner featuring high-scoring non-archived photos, smart contextual location/year subtitles, and automatic suppression of missing locations or invalid placeholder/epoch dates (`< 1995` or `> 2100`)
- **On This Day** — Photos taken on today's date in previous years (pinned at the start of Memories)
- **Spotlight on a Day** — Curated highlight of a standout day from your library
- **Featured Moment & Video Spotlight** — Highlights a standout photo and a featured video from non-archived media
- **Album Pick & People Spotlight** — Showcases a selected album or named person carousel alongside a fullscreen **Story Viewer** (`story_viewer.js`) with preview cards and grid overview

### 📊 Statistics Dashboard
- **Library & Growth Metrics** — Total photos/videos, storage split bar, monthly upload/growth rate, current storage, end-of-year estimate, and Last 3 Months / This Year cards
- **Storage Trend & Frequency Charts** — Interactive cumulative **Storage Trend** SVG chart (`1Y` / `5Y` / `Max`), yearly bar charts, year stepper, and **theme-matched donut charts** (`--chart-photos`, `--chart-videos`)
- **Activity Heatmaps** — Multi-year GitHub-style calendar heatmap (`All Time` and per-year views) plus clickable monthly breakdown tiles

### 🔧 Metadata & Editing
- **EXIF Viewer** — View resolution, file size, camera make/model, f-stop, exposure time, focal length, and ISO
- **Date & Time Editing** — Edit photo dates with a scroll-wheel date picker or raw input, with AM/PM support
- **Filename Renaming** — Rename files directly from the info panel
- **Fix Date from Filename** — Automatically extract and set the date from common filename patterns (e.g., `20231225_143022.jpg`)
- **GPS Coordinate Editing** — Manually set or correct latitude/longitude with live map preview
- **Open in System** — Open the photo in your OS default viewer or reveal it in File Explorer
- **Metadata Refresh** — Re-read EXIF data from disk for individual photos or the entire library

### 🔄 Scanning & Maintenance
- **Directory Scanning** — Point the app at any folder and it recursively indexes all photos and videos (with cancel capability)
- **Background Processing** — Scanning, face detection, and geocoding run in background threads
- **Scan Status** — Real-time progress indicator in the sidebar
- **Cache Rebuild** — Regenerate all thumbnails from scratch
- **Missing File Detection** — Find and clean up database entries for files that no longer exist on disk
- **Safe Face Rescan** — Re-detect faces without losing your named person groups

### ⚡ Performance & Animations
- **Predictive Skeleton Grids** — Saves recent group aspect-ratio snapshots in `localStorage` (`PredictiveSkeleton`) and decodes images smoothly (`img.decode()`) before reveal
- **Background Image Prefetching** — Silently preloads adjacent full-resolution images (`next 2`, `prev 1`) into memory while viewing a photo
- **GPU-Composited FLIP Animations** — `runSharedElementTransition` flies photos out of the grid into the lightbox and recovers cleanly if interrupted mid-flight
- **Morphing Crop Window & Map Dot Reveal** — The lightbox frame smoothly morphs aspect ratio to fit media, while Leaflet location cards feature a canvas **Dot Matrix Map Reveal** transition
- **Simple Slide & Animation Toggles** — Options in Settings to use classic full-screen slides (`Simple Slide`), disable lightbox zoom transitions, or enable **Low Graphics Mode**
- **Instant Thumbnail Placeholders** — Displays stretched thumbnails immediately while full-resolution media loads behind the scenes
- **Debounced UI Rendering** — Defers heavy face/map DOM updates during rapid keyboard navigation
- **Video Loading States** — Custom PiP-ready HTML5 video controls with spinners and timeout recovery
- **360px WebP Thumbnail Caching** — Generates and caches MD5-keyed `360×360` WebP thumbnails for fast grid loading
- **Server & Client Caching** — In-memory server API cache (`api_cache`) paired with client cache policies and background progressive hero loading

### 📱 Progressive Web App
- **Installable** — Add to your home screen on mobile or desktop via the PWA manifest
- **Standalone Mode** — Runs in its own window without browser chrome
- **Service Worker** — Offline-capable with static asset caching

---

## 🛠️ Tech Stack

| Layer | Technology |
|-------|-----------|
| **Desktop & Backend** | Rust (Tokio + Axum + Tao + Wry WebView2) |
| **Database** | SQLite (WAL mode + FTS5 full-text search) |
| **Frontend** | Vanilla HTML/CSS/JS, MiniJinja Templates, Lucide Icons |
| **Face Detection** | ONNX Runtime — YuNet ONNX |
| **Face Recognition** | ONNX Runtime — SFace ONNX |
| **Semantic Search & Tagging** | ONNX Runtime — CLIP ViT-B/32 (Vision + Pure-Rust BPE Text) |
| **Image & Video Processing** | `image`, `nom-exif`, `img-parts`, bundled `ffmpeg`/`ffprobe` |
| **Maps** | Leaflet.js + OpenStreetMap |

All AI models and media tools are bundled locally in `assets/`. **No API keys, no cloud services, no Python installation required.**

---

## 🚀 Getting Started

### Quick Start (Windows)

Run the pre-built desktop binary directly or pull latest updates and launch via:

```
Start Project Gallery One.bat
```

Or double-click `Project Gallery One.exe` directly.

### Building from Source

```bash
# Clone the repository (requires Git LFS for prebuilt exe & ONNX models)
git clone https://github.com/9Logics/Smart-Gallery.git
cd Smart-Gallery

# Run unit & ONNX inference tests
cargo test

# Build release executable + update root Project Gallery One.exe & DirectML.dll
compile_exe.bat
```

### Running, CLI Flags & Auto-Updates

- **Launcher (`Start Project Gallery One.bat`)** — Pulls updates via `git pull` on startup, then launches `Project Gallery One.exe` (or falls back to `cargo run --release`).
- **In-App GitHub Updater** — **Settings → App updates** runs `git pull` via `POST /api/system/update` when a `.git` repository is present; standalone `.exe` installs without `.git` skip pulling safely.
- **CLI Options** — Pass `--headless` to run the Axum HTTP server without opening the WebView2 desktop window, and `--port <PORT>` to specify a listening port (default `5000`, falling back to an available port in GUI mode). Set `GALLERY_CACHE_DIR` to customize cache storage.

### First-Time Setup

1. Navigate to **Settings** in the sidebar
2. Set your **Scanned folder** — the root directory containing your photos and videos
3. Click **Scan folder** — the app will recursively index all supported media files
4. Face detection, geocoding, and scene classification run in the background

---

## 📁 Project Structure

```
Project Gallery One/
├── Cargo.toml                # Rust manifest & dependencies
├── Cargo.lock                # Reproducible dependency lockfile
├── Project Gallery One.exe   # Native Windows WebView2 desktop binary (Git LFS)
├── DirectML.dll              # DirectML runtime dependency (Git LFS)
├── Start Project Gallery One.bat
├── compile_exe.bat           # Builds --release and updates Project Gallery One.exe
├── LICENSE                   # MIT License
│
├── src/
│   ├── main.rs               # Desktop shell (Tao + Wry WebView2, single-instance, 30-day trash purge)
│   ├── config.rs             # Paths, models, FFmpeg/FFprobe, cache resolution
│   ├── app_state.rs          # Scan queue, hero cache, API cache, lazy AI engines
│   ├── ai/                   # YuNet + SFace, DBSCAN clustering, CLIP Vision/Text & pure-Rust BPE
│   ├── api/                  # Axum REST endpoints (~65 routes)
│   ├── db/                   # SQLite WAL + FTS5 schema, matchers, smart date parser, queries
│   └── media/                # Phased parallel scanner, HEIC/EXIF/video/dHash, Nominatim geocoding
│
├── ui/
│   ├── templates/            # MiniJinja HTML templates & view partials
│   └── static/               # CSS, JS views, icons, Leaflet assets
│
├── assets/
│   ├── bin/                  # Bundled ffmpeg.exe & ffprobe.exe
│   └── models/               # YuNet, SFace, CLIP Vision/Text quantized ONNX + tokenizer.json
│
└── .cache/                   # Auto-generated (gitignored)
    ├── gallery.db            # SQLite database (WAL mode + FTS5)
    ├── thumbnails/           # Cached 360px WebP thumbnails
    ├── hero_cache.json       # Cached hero aesthetic scores
    ├── window_state.json     # Remembered desktop window geometry
    └── webview_data_rust/    # Persistent WebView2 profile/cache
```

---

## 🗄️ Database Schema

Project Gallery One uses SQLite (WAL mode) with the following tables:

| Table | Purpose |
|-------|---------|
| `photos` | Core photo/video metadata — path, date, dimensions, GPS, EXIF camera info, hash, favorite/archive/trash state |
| `faces` | Detected face bounding boxes, crop metadata, and person assignments linked to `photos` and `people` |
| `face_embeddings` | Sidecar BLOB storage for 128-D SFace face embeddings |
| `photo_embeddings` | Sidecar BLOB storage for 512-D CLIP vision embeddings |
| `people` | Named person identities with cover face references |
| `albums` | User-created virtual albums with cover photos |
| `album_photos` | Many-to-many junction between albums and photos |
| `geocoding_cache` | Cached reverse geocoding results to avoid redundant API calls |
| `photos_fts` | SQLite FTS5 virtual table kept in sync via triggers for instant full-text search |
| `settings` | Key-value store for app configuration (scan folder, theme, hero overrides, etc.) |

---

## 🤖 AI Models

All models run **locally** via embedded ONNX Runtime (`ort`) — zero Python or cloud dependencies.

| Model | Purpose | Size |
|-------|---------|------|
| **YuNet** (`face_detection_yunet_2023mar.onnx`) | Face detection — locates faces in photos and video thumbnails | ~230 KB |
| **SFace** (`face_recognition_sface_2021dec.onnx`) | Face recognition — 128-D embeddings for DBSCAN clustering | ~37 MB |
| **CLIP ViT-B/32 Vision & Text (Quantized)** | Semantic search, 80-tag object tagging, & hero scene filtering | ~146 MB |

Models and FFmpeg/FFprobe binaries live in `assets/` (tracked via Git LFS).

---

## ⌨️ Keyboard Shortcuts

| Key | Action |
|-----|--------|
| `Ctrl+K` / `Cmd+K` | Focus search bar from anywhere |
| `↑` / `↓` / `Home` / `End` / `Enter` | Navigate and select search suggestions |
| `←` / `→` | Navigate between photos/media (Lightbox & Story Viewer) |
| `Space` | Play/pause video (Lightbox) or pause/resume story (Story Viewer) |
| `↑` / `↓` | Adjust video volume ±10% (Lightbox video) |
| `M` | Mute/unmute video (Lightbox video) |
| `Escape` | Close Lightbox, Story Grid, Story Viewer, or search suggestions |
| `Shift + Click` | Range-select photos in the timeline grid |

---

## 📄 License

This project is licensed under the **MIT License** — see the [LICENSE](LICENSE) file for details.

Copyright © 2026 [9Logics](https://github.com/9Logics)

---

<div align="center">

**Built with ❤️ for photographers who value privacy and local-first software.**

</div>

