<div align="center">

# 📸 Project Gallery One

**A self-hosted, Google Photos-style gallery for your local photo and video library.**

Built with Rust + Axum + WebView2 · Native ONNX AI (YuNet, SFace, CLIP) · Zero Cloud Dependencies

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](https://www.rust-lang.org/)
[![ONNX Runtime](https://img.shields.io/badge/ONNX_Runtime-2.0-blue.svg)](https://onnxruntime.ai/)

</div>

---

## 🚀 Recent Updates (October 2026)
- **Massive Performance Rework** - Rewrote the background scanning engine to use parallel processing (multiprocessing pool) for blazing-fast EXIF extraction and thumbnail generation.
- **Batched AI Inference** - Drastically improved scan speeds by batching Face Detection and CLIP model inputs (processing arrays of 32 images simultaneously).
- **ONNX Model Swap** - Completely removed heavy PyTorch dependencies in favor of ultra-lightweight ONNX models for scene classification, saving ~2GB of storage and reducing RAM overhead.
- **Database Architecture Overhaul** - Separated heavy embedding BLOBs into sidecar tables, enabled WAL (Write-Ahead Logging) mode, and integrated FTS5 for zero-latency, full-text instant searching. Say goodbye to 'database locked' errors!

---

## ✨ Features

### 🖼️ Photo & Video Management
- **Unified Timeline** — Browse your entire photo & video library in a single, scrollable grid sorted by date
- **Multi-Format Support** — JPG, JPEG, PNG, HEIC/HEIF, WEBP, MP4, MOV, M4V, HEVC, AVI, MKV, WEBM, and more
- **Favorites** — Star your best photos for quick access
- **Archive** — Hide photos from your main feed without deleting them
- **Trash & Recovery** — Soft-delete with full restore capability; permanent purge when ready
- **Bulk Operations** — Select multiple photos to trash, archive, or add to albums at once
- **Duplicate Detection** — Finds duplicate files via perceptual hashing and lets you resolve them in a side-by-side comparison view
- **File Copy** — Copy photos to a new location directly from the app

### 🔍 Search & Filtering
- **Smart Search** — Search by people, places, dates, filenames, or file types with autocomplete suggestions
- **Advanced Filters** — Filter by person, place, album, media type, year, and month — all combinable
- **Date Navigation** — Scroll-linked date badge shows your position in the timeline as you browse
- **Sort Options** — Sort by date (newest/oldest first), filename, or file size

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
- **Scene Recognition** — MobileNetV2 ONNX model classifies photos as landscapes, nature, animals, flowers, and more
- **Blur Detection** — Laplacian variance analysis automatically filters out blurry photos from hero backgrounds
- **Welcome Hero** — AI-curated scenic slideshow on the home page, prioritizing high-quality photos from 2020+
- **Smart Caching** — Scene classification results are cached to JSON for instant subsequent lookups

### 🎞️ Memories
- **Welcome Hero Slideshow** — Cinematic crossfading hero banner with your best scenic photos (auto-refreshes when idle)
- **On This Day** — Photos taken on today's date in previous years (Pinned to the start of your memories)
- **Spotlight on a Day** — AI-curated highlight of a standout day from your library
- **Featured Moment** — A single standout photo picked by the curation algorithm
- **Video Spotlight** — A featured video from your collection
- **Album Pick** — A random album showcased with its cover photo
- **People Spotlight** — Highlights a named person with their photo count, shared photos, and a carousel

### 📊 Statistics Dashboard
- **Library Overview** — Total photos, videos, and storage breakdown
- **Yearly & Monthly Charts** — Interactive bar/line charts showing photo & video counts over time
- **Storage Analysis** — Track how much disk space photos vs. videos consume per year/month
- **Activity Heatmap** — GitHub-style contribution heatmap showing your photo-taking frequency
- **Calendar View** — Full calendar visualization of daily photo counts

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
- **True Virtualized Grid** — Scroll through tens of thousands of photos smoothly with instant native scrollbar sizing and ghost container rendering.
- **Background Image Prefetching** — Silently preloads the next and previous full-resolution images into memory while you view the current photo
- **Hardware-Accelerated FLIP Animations** — Photos perfectly spring out of the grid and fly into the center of the screen
- **Morphing Crop Window** — The lightbox frame elegantly morphs its aspect ratio to frame your media instead of jarringly snapping
- **Simple Slide Mode** — Toggle in settings to disable crop-window morphing for a classic full-screen slide transition
- **Disable Lightbox Animations** — Toggle to disable the FLIP "fly-out" effect for maximum responsiveness
- **Instant Thumbnail Placeholders** — Bypasses "blank screen" flashes by stretching thumbnails to exact target dimensions while full-res loads
- **Debounced UI Rendering** — Heavy DOM operations (Maps, Face lists) are bypassed during rapid keyboard navigation to prevent frame drops
- **Video Loading States** — Spinners and 10-second timeout error handlers ensure robust video playback without freezing the UI
- **Thumbnail Caching** — Generates and caches 300px thumbnails for instant grid loading
- **Server-Side API Cache** — In-memory response caching with automatic invalidation on mutations
- **Client-Side Session Cache** — Browser `sessionStorage` caching of API responses for instant navigation
- **Lazy Hero Loading** — First hero image loads instantly; remaining images load progressively in the background
- **Low Graphics Mode** — Toggle to disable animations for better performance on slower machines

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

# Build release executable + update root Project Gallery One.exe
compile_exe.bat
```

### First-Time Setup

1. Navigate to **Settings** in the sidebar
2. Set your **Scan Folder** — the root directory containing your photos and videos
3. Click **Scan Directory** — the app will recursively index all supported media files
4. Face detection, geocoding, and scene classification will run automatically in the background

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
│   ├── main.rs               # Desktop shell (Tao + Wry WebView2, single-instance, tray/trash purge)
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

Project Gallery One uses SQLite with the following tables:

| Table | Purpose |
|-------|---------|
| `photos` | Core photo/video metadata — path, date, dimensions, GPS, EXIF camera info, hash |
| `faces` | Detected face bounding boxes and 128-D embeddings, linked to photos and people |
| `people` | Named person identities with cover face references |
| `albums` | User-created albums with cover photos |
| `album_photos` | Many-to-many junction between albums and photos |
| `geocoding_cache` | Cached reverse geocoding results to avoid redundant API calls |
| `settings` | Key-value store for app configuration (scan folder, etc.) |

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
| `←` / `→` | Navigate between photos in lightbox |
| `Escape` | Close lightbox or modal |
| `Delete` | Trash the current photo |
| `F` | Toggle favorite |

---

## 📄 License

This project is licensed under the **MIT License** — see the [LICENSE](LICENSE) file for details.

Copyright © 2026 [9Logics](https://github.com/9Logics)

---

<div align="center">

**Built with ❤️ for photographers who value privacy and local-first software.**

</div>

