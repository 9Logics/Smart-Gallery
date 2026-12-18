// Extracted Lightbox Logic & Shared Element Motion Engine
let lightboxMorphGen = 0;
let activeLightboxMorphAnim = null;
let activeLightboxBackdropAnim = null;
let lightboxCleanupTimer = null;

/**
 * Reusable GPU-composited FLIP Shared Element Transition (Rules 1, 7, 15, 17).
 * Uses translate3d + scale around center center so layout never thrashes and
 * mid-flight calls cancel cleanly before starting the next trajectory.
 */
window.runSharedElementTransition = function runSharedElementTransition(sourceEl, targetEl, options = {}) {
    if (!targetEl) return null;
    const prefersReduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (prefersReduced || localStorage.getItem('disableLightboxAnim') === 'true') return null;

    const fromRect = options.fromRect || (sourceEl ? sourceEl.getBoundingClientRect() : null);
    const toRect = options.toRect || targetEl.getBoundingClientRect();
    if (!fromRect || !fromRect.width || !fromRect.height || !toRect.width || !toRect.height) return null;

    if (targetEl.__sharedAnim) {
        try { targetEl.__sharedAnim.cancel(); } catch (_) {}
        targetEl.__sharedAnim = null;
    }

    const prevOrigin = targetEl.style.transformOrigin;
    targetEl.style.transformOrigin = 'center center';

    const dx = (fromRect.left + fromRect.width / 2) - (toRect.left + toRect.width / 2);
    const dy = (fromRect.top + fromRect.height / 2) - (toRect.top + toRect.height / 2);
    const sx = Math.max(0.05, fromRect.width / toRect.width);
    const sy = Math.max(0.05, fromRect.height / toRect.height);

    const anim = targetEl.animate(
        [
            { transform: `translate3d(${dx}px, ${dy}px, 0px) scale(${sx}, ${sy})`, opacity: options.fromOpacity ?? 0.92 },
            { transform: 'translate3d(0px, 0px, 0px) scale(1, 1)', opacity: options.toOpacity ?? 1 }
        ],
        {
            duration: options.duration || 240,
            easing: options.easing || 'cubic-bezier(0.23, 1, 0.32, 1)',
            fill: options.fill || 'none'
        }
    );

    targetEl.__sharedAnim = anim;
    anim.onfinish = () => {
        if (targetEl.__sharedAnim === anim) targetEl.__sharedAnim = null;
        targetEl.style.transformOrigin = prevOrigin;
        if (typeof options.onfinish === 'function') options.onfinish();
    };
    anim.oncancel = () => {
        if (targetEl.__sharedAnim === anim) targetEl.__sharedAnim = null;
        targetEl.style.transformOrigin = prevOrigin;
    };
    return anim;
};

function cancelInFlightLightboxAnimations() {
    if (lightboxCleanupTimer) {
        clearTimeout(lightboxCleanupTimer);
        lightboxCleanupTimer = null;
    }
    if (activeLightboxMorphAnim) {
        try { activeLightboxMorphAnim.cancel(); } catch (_) {}
        activeLightboxMorphAnim = null;
    }
    if (activeLightboxBackdropAnim) {
        try { activeLightboxBackdropAnim.cancel(); } catch (_) {}
        activeLightboxBackdropAnim = null;
    }
}

function openLightbox(path) {
    const index = state.lightboxPhotos.findIndex(p => p.path === path || p.file_path === path);
    if (index === -1) return;

    const myGen = ++lightboxMorphGen;
    const frame = document.getElementById('lightbox-morph-frame');
    const container = document.getElementById('lightbox-media-container');
    const main = document.querySelector('.lightbox-main');
    const sidebar = document.querySelector('.lightbox-sidebar');

    // If closing was mid-flight, capture current on-screen frame before interrupting cleanly
    let liveMidFlightRect = null;
    if (!elements.lightbox.classList.contains('hidden') && frame && activeLightboxMorphAnim) {
        liveMidFlightRect = frame.getBoundingClientRect();
    }
    cancelInFlightLightboxAnimations();

    state.lightboxIndex = index;

    let startRect = liveMidFlightRect;
    const thumbImg = document.querySelector(`.photo-card[data-path="${CSS.escape(path)}"] img, .story-grid-item[data-path="${CSS.escape(path)}"]`);
    if (thumbImg) {
        if (!startRect) startRect = thumbImg.getBoundingClientRect();
        elements.lightboxImg.src = thumbImg.src;
        elements.lightboxImg.style.opacity = '1';
        elements.lightboxImg.style.objectFit = 'cover';
        elements.lightboxImgBuffer.style.objectFit = 'cover';
    }

    elements.lightbox.classList.remove('hidden');
    elements.lightbox.style.animation = 'none';
    elements.lightbox.style.opacity = '1';
    initFilmstrip();

    // Sync info panel state synchronously before measuring target bounds
    elements.lightboxSidebar.style.transition = 'none';
    if (state.isLightboxInfoOpen) {
        elements.lightbox.classList.add('info-open');
        elements.lightboxSidebar.classList.remove('hidden');
        elements.lightboxSidebar.classList.add('open');
        elements.lightboxInfoToggle.style.backgroundColor = 'var(--accent-color)';
    } else {
        elements.lightbox.classList.remove('info-open');
        elements.lightboxSidebar.classList.add('hidden');
        elements.lightboxSidebar.classList.remove('open');
        elements.lightboxInfoToggle.style.backgroundColor = 'rgba(15, 22, 38, 0.6)';
    }
    void elements.lightboxSidebar.offsetWidth;
    requestAnimationFrame(() => requestAnimationFrame(() => {
        if (elements.lightboxSidebar) elements.lightboxSidebar.style.transition = '';
    }));

    const prefersReduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const disableAnim = prefersReduced || localStorage.getItem('disableLightboxAnim') === 'true';

    // Render target bounds immediately (pure final geometry on frame) before computing inverse scale
    renderLightboxPhoto();

    if (!disableAnim && elements.lightbox) {
        activeLightboxBackdropAnim = elements.lightbox.animate(
            [{ opacity: liveMidFlightRect ? 0.8 : 0 }, { opacity: 1 }],
            { duration: 200, easing: 'cubic-bezier(0.23, 1, 0.32, 1)', fill: 'none' }
        );
    }

    if (startRect && frame && container && !disableAnim && startRect.width > 0 && startRect.height > 0) {
        if (main) main.style.animation = 'none';
        frame.style.transition = 'none';
        frame.style.transform = '';
        frame.style.opacity = '1';

        if (sidebar && state.isLightboxInfoOpen) {
            sidebar.style.animation = 'none';
            void sidebar.offsetWidth;
            sidebar.style.animation = 'lightboxSlideInRight 0.26s cubic-bezier(0.23, 1, 0.32, 1) forwards';
        }

        const restRect = frame.getBoundingClientRect();
        if (restRect.width > 0 && restRect.height > 0) {
            activeLightboxMorphAnim = window.runSharedElementTransition(null, frame, {
                fromRect: startRect,
                toRect: restRect,
                fromOpacity: 0.94,
                toOpacity: 1,
                duration: 240,
                easing: 'cubic-bezier(0.23, 1, 0.32, 1)',
                onfinish: () => {
                    if (myGen !== lightboxMorphGen) return;
                    activeLightboxMorphAnim = null;
                    elements.lightboxImg.style.objectFit = '';
                    elements.lightboxImgBuffer.style.objectFit = '';
                    if (sidebar && state.isLightboxInfoOpen) sidebar.style.animation = '';
                }
            });
        }
    } else if (main && !disableAnim) {
        main.animate(
            [{ transform: 'scale(0.96)', opacity: 0 }, { transform: 'scale(1)', opacity: 1 }],
            { duration: 220, easing: 'cubic-bezier(0.23, 1, 0.32, 1)', fill: 'none' }
        );
    }
}

function closeLightbox() {
    if (elements.lightbox.classList.contains('hidden')) return;

    const myGen = ++lightboxMorphGen;

    // Clear video states immediately
    if (state.videoLoadTimeout) clearTimeout(state.videoLoadTimeout);
    const spinner = document.getElementById('video-loading-spinner');
    const errMsg = document.getElementById('video-error-msg');
    if (spinner) spinner.classList.add('hidden');
    if (errMsg) errMsg.classList.add('hidden');
    elements.lightboxVideo.pause();
    const controlsContainer = document.getElementById('custom-video-controls-container');
    if (controlsContainer) controlsContainer.classList.add('hidden');

    const frame = document.getElementById('lightbox-morph-frame');
    const sidebar = document.querySelector('.lightbox-sidebar');
    const prefersReduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const disableAnim = prefersReduced || localStorage.getItem('disableLightboxAnim') === 'true';

    // Capture live on-screen bounds if opening animation was interrupted mid-flight!
    const liveRect = frame ? frame.getBoundingClientRect() : null;
    cancelInFlightLightboxAnimations();

    if (disableAnim) {
        completeClose(myGen);
        return;
    }

    const path = state.lightboxPhotos[state.lightboxIndex]?.path;
    const thumbImg = path ? document.querySelector(`.photo-card[data-path="${CSS.escape(path)}"] img, .story-grid-item[data-path="${CSS.escape(path)}"]`) : null;

    let isVisible = false;
    let thumbRect = null;
    if (thumbImg) {
        thumbRect = thumbImg.getBoundingClientRect();
        isVisible = (
            thumbRect.width > 0 &&
            thumbRect.height > 0 &&
            thumbRect.bottom >= 0 &&
            thumbRect.right >= 0 &&
            thumbRect.top <= (window.innerHeight || document.documentElement.clientHeight) &&
            thumbRect.left <= (window.innerWidth || document.documentElement.clientWidth)
        );
    }

    if (sidebar && elements.lightbox.classList.contains('info-open')) {
        sidebar.style.animation = 'none';
        void sidebar.offsetWidth;
        sidebar.style.animation = 'lightboxSlideOutRight 0.2s cubic-bezier(0.23, 1, 0.32, 1) forwards';
    }

    activeLightboxBackdropAnim = elements.lightbox.animate(
        [{ opacity: 1 }, { opacity: 0 }],
        { duration: 210, easing: 'cubic-bezier(0.23, 1, 0.32, 1)', fill: 'forwards' }
    );

    if (frame && isVisible && thumbRect && liveRect && liveRect.width > 0 && liveRect.height > 0) {
        frame.style.transition = 'none';
        frame.style.transform = '';
        frame.style.transformOrigin = 'center center';
        elements.lightboxImg.style.objectFit = 'cover';
        elements.lightboxImgBuffer.style.objectFit = 'cover';

        const restRect = frame.getBoundingClientRect();
        if (restRect.width > 0 && restRect.height > 0) {
            const startDx = (liveRect.left + liveRect.width / 2) - (restRect.left + restRect.width / 2);
            const startDy = (liveRect.top + liveRect.height / 2) - (restRect.top + restRect.height / 2);
            const startSx = Math.max(0.05, liveRect.width / restRect.width);
            const startSy = Math.max(0.05, liveRect.height / restRect.height);

            const endDx = (thumbRect.left + thumbRect.width / 2) - (restRect.left + restRect.width / 2);
            const endDy = (thumbRect.top + thumbRect.height / 2) - (restRect.top + restRect.height / 2);
            const endSx = Math.max(0.05, thumbRect.width / restRect.width);
            const endSy = Math.max(0.05, thumbRect.height / restRect.height);

            activeLightboxMorphAnim = frame.animate(
                [
                    { transform: `translate3d(${startDx}px, ${startDy}px, 0px) scale(${startSx}, ${startSy})`, opacity: 1 },
                    { transform: `translate3d(${endDx}px, ${endDy}px, 0px) scale(${endSx}, ${endSy})`, opacity: 0.72 }
                ],
                { duration: 220, easing: 'cubic-bezier(0.23, 1, 0.32, 1)', fill: 'forwards' }
            );
            activeLightboxMorphAnim.onfinish = () => {
                if (myGen === lightboxMorphGen) completeClose(myGen);
            };
            return;
        }
    }

    // Interruptible fallback exit without blocking re-open
    if (frame) {
        activeLightboxMorphAnim = frame.animate(
            [{ transform: 'scale(1)', opacity: 1 }, { transform: 'scale(0.95)', opacity: 0 }],
            { duration: 180, easing: 'cubic-bezier(0.23, 1, 0.32, 1)', fill: 'forwards' }
        );
    }
    lightboxCleanupTimer = setTimeout(() => {
        if (myGen === lightboxMorphGen) completeClose(myGen);
    }, 200);
}

function completeClose(expectedGen) {
    if (typeof expectedGen === 'number' && expectedGen !== lightboxMorphGen) return;
    cancelInFlightLightboxAnimations();

    elements.lightbox.classList.add('hidden');
    elements.lightbox.classList.remove('info-open');
    elements.lightbox.style.animation = '';
    elements.lightbox.style.opacity = '';
    state.lightboxIndex = -1;
    resetZoom();

    elements.lightboxImg.src = '';
    elements.lightboxImgBuffer.src = '';
    elements.lightboxVideo.src = '';
    const wrapper = document.getElementById('custom-video-wrapper');
    if (wrapper) wrapper.classList.add('hidden');
    const controlsContainer = document.getElementById('custom-video-controls-container');
    if (controlsContainer) controlsContainer.classList.add('hidden');

    const frame = document.getElementById('lightbox-morph-frame');
    if (frame) {
        frame.style.transition = '';
        frame.style.transform = '';
        frame.style.transformOrigin = '';
        frame.style.opacity = '';
        frame.style.width = '';
        frame.style.height = '';
    }
    elements.lightboxImg.style.objectFit = '';
    elements.lightboxImgBuffer.style.objectFit = '';

    const sidebar = document.querySelector('.lightbox-sidebar');
    if (sidebar) {
        sidebar.style.animation = '';
        sidebar.style.transition = '';
    }
}

function showPrevPhoto() {
    if (state.lightboxIndex > 0) {
        state.lightboxIndex--;
        state.lastNavTime = Date.now();
        renderLightboxPhoto('prev');
        updateFilmstripUI();
    }
}

function showNextPhoto() {
    if (state.lightboxIndex < state.lightboxPhotos.length - 1) {
        state.lightboxIndex++;
        state.lastNavTime = Date.now();
        renderLightboxPhoto('next');
        updateFilmstripUI();
    }
}

function toggleLightboxInfo() {
    state.isLightboxInfoOpen = !state.isLightboxInfoOpen;
    if (state.isLightboxInfoOpen) {
        elements.lightboxSidebar.classList.remove('hidden');
        elements.lightbox.classList.add('info-open');
        setTimeout(() => elements.lightboxSidebar.classList.add('open'), 10);
        elements.lightboxInfoToggle.style.backgroundColor = 'var(--accent-color)';
    } else {
        elements.lightboxSidebar.classList.remove('open');
        elements.lightbox.classList.remove('info-open');
        setTimeout(() => elements.lightboxSidebar.classList.add('hidden'), 300);
        elements.lightboxInfoToggle.style.backgroundColor = 'rgba(15, 22, 38, 0.6)';
    }
    
    // Invalidate map size after panel transitions
    setTimeout(() => {
        if (state.map) state.map.invalidateSize();
    }, 200);
}

function updateVolumeUI() {
    const video = elements.lightboxVideo;
    const muteBtn = document.getElementById('video-mute-btn');
    const volumeSlider = document.getElementById('video-volume');
    if (!video || !muteBtn || !volumeSlider) return;
    
    if (document.activeElement !== volumeSlider) {
        volumeSlider.value = video.muted ? 0 : video.volume;
    }

    const pct = (volumeSlider.value / 1) * 100;
    volumeSlider.style.background = `linear-gradient(to right, var(--accent-color) ${pct}%, rgba(255, 255, 255, 0.2) ${pct}%)`;

    let targetIcon = 'volume-2';
    if (video.muted || video.volume == 0) {
        targetIcon = 'volume-x';
    } else if (video.volume < 0.5) {
        targetIcon = 'volume-1';
    }

    if (muteBtn.dataset.currentIcon !== targetIcon) {
        muteBtn.innerHTML = `<i data-lucide="${targetIcon}" style="width:18px; height:18px;"></i>`;
        muteBtn.dataset.currentIcon = targetIcon;
        lucide.createIcons();
    }
}

function formatVideoTime(seconds) {
    if (isNaN(seconds) || seconds === Infinity) return "0:00";
    const h = Math.floor(seconds / 3600);
    const m = Math.floor((seconds % 3600) / 60);
    const s = Math.floor(seconds % 60);
    
    const parts = [];
    if (h > 0) parts.push(h);
    parts.push(h > 0 ? String(m).padStart(2, '0') : m);
    parts.push(String(s).padStart(2, '0'));
    return parts.join(':');
}

function formatPhotoDate(dateStr) {
    if (!dateStr) return 'Unknown date';
    const s = String(dateStr).trim();
    const match = s.match(/^(\d{4})/);
    if (match) {
        const yr = parseInt(match[1], 10);
        if (yr < 1995 || yr > 2100) return 'Unknown date';
    }
    try {
        const date = new Date(s.replace(' ', 'T'));
        if (isNaN(date.getTime()) || date.getFullYear() < 1995 || date.getFullYear() > 2100) return 'Unknown date';
        
        // Use device's native region/locale for completely localized date and time!
        const options = { 
            weekday: 'long', 
            year: 'numeric', 
            month: 'long', 
            day: 'numeric',
            hour: 'numeric',
            minute: '2-digit'
        };
        return date.toLocaleString(undefined, options);
    } catch (e) {
        return 'Unknown date';
    }
}

function renderLightboxMap(photo) {
    const mapSection = document.getElementById('photo-map').parentNode;
    
    function formatLocationSplit(placeName) {
        if (!placeName) return { address: 'Unknown Location', poi: 'Unknown' };
        const parts = placeName.split(',').map(p => p.trim());
        if (parts.length <= 1) return { address: placeName, poi: placeName };
        let poi = parts[0];
        if (/^\d+[A-Za-z]?$/.test(parts[0]) && parts.length > 1) {
            poi = parts[1];
        }
        return { address: placeName, poi: poi };
    }

    const topAddress = photo.full_address || photo.place_name || 'Unknown Location';
    const pillsContainer = document.getElementById('photo-location-pills');
    
    function renderPills() {
        const addressContainer = document.getElementById('photo-location-address');
        if (addressContainer) {
            addressContainer.style.display = '-webkit-box';
            addressContainer.innerText = topAddress;
            addressContainer.title = topAddress;
        }

        if (!pillsContainer) return;
        pillsContainer.innerHTML = '';
        
        let pillText = photo.place_name || 'Unknown Location';
        if (pillText === 'Coordinates 0,0 error') pillText = 'Unknown Location';
        
        const pill = document.createElement('div');
        pill.style.cssText = 'background: rgba(255,255,255,0.08); padding: 4px 10px; border-radius: 12px; font-size: 12px; color: var(--text-main); cursor: pointer; display: flex; align-items: center; gap: 4px; transition: background 0.2s, transform 0.1s;';
        
        pill.onmouseenter = () => pill.style.background = 'rgba(255,255,255,0.15)';
        pill.onmouseleave = () => pill.style.background = 'rgba(255,255,255,0.08)';
        pill.onmousedown = () => pill.style.transform = 'scale(0.95)';
        pill.onmouseup = () => pill.style.transform = 'scale(1)';
        pill.title = 'Search for "' + pillText + '"';
        
        pill.innerHTML = `<i data-lucide="map-pin" style="width:12px; height:12px; fill:rgba(255,255,255,0.1);"></i> <span>${pillText}</span>`;
        
        if (pillText !== 'Unknown Location') {
            pill.onclick = () => {
                if (typeof state !== 'undefined' && state.filters) {
                    state.filters.search = pillText;
                    const searchInput = document.getElementById('search-input');
                    if (searchInput) {
                        searchInput.value = pillText;
                        const clearBtn = document.getElementById('clear-search-btn');
                        if (clearBtn) clearBtn.classList.remove('hidden');
                    }
                    closeLightbox();
                    if (typeof switchView === 'function') switchView('photos');
                    if (typeof applyFilters === 'function') applyFilters();
                }
            };
        } else {
            pill.style.cursor = 'default';
        }
        
        pillsContainer.appendChild(pill);
        if (typeof lucide !== 'undefined') lucide.createIcons({root: pillsContainer});
    }

    if (typeof L === 'undefined') {
        console.log("[WARNING] Leaflet JS library is not loaded.");
        document.getElementById('photo-map').style.display = 'none';
        renderPills();
        return;
    }

    const photoMapEl = document.getElementById('photo-map');

    if (photo.latitude !== null && photo.longitude !== null && !isNaN(photo.latitude) && !isNaN(photo.longitude)) {
        if (photo.latitude === 0 && photo.longitude === 0) {
            window.MapDotMatrix?.getOrCreate(photoMapEl)?.finish();
            photoMapEl.style.display = 'none';
            renderPills();
            return;
        }

        photoMapEl.style.display = 'block';
        renderPills();

        const mapCtrl = window.MapDotMatrix
            ? window.MapDotMatrix.getOrCreate(photoMapEl, {
                spacing: 10,
                dotRadius: 1.5,
                showLabel: false,
                revealDuration: 540
            })
            : null;
        if (mapCtrl) mapCtrl.startLoading(1600);
        
        // Timeout prevents leaflet sizing issue inside flex panels
        setTimeout(() => {
            try {
                if (!state.map) {
                    state.map = L.map('photo-map', {
                        zoomControl: false,
                        attributionControl: false
                    });
                    state.lightboxTileLayer = L.tileLayer('https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png').addTo(state.map);
                    if (window.MapDotMatrix) {
                        window.MapDotMatrix.bindTileLayer(photoMapEl, state.lightboxTileLayer, {
                            spacing: 10,
                            dotRadius: 1.5,
                            showLabel: false,
                            revealDuration: 540,
                            maxWaitMs: 1500
                        });
                    }
                }
                
                const coords = [photo.latitude, photo.longitude];
                state.map.setView(coords, 13);
                
                if (state.mapMarker) {
                    state.mapMarker.setLatLng(coords);
                } else {
                    state.mapMarker = L.marker(coords).addTo(state.map);
                }
                
                // Force size recalculation to prevent gray tiles
                state.map.invalidateSize(true);

                if (state.lightboxTileLayer && !state.lightboxTileLayer.isLoading()) {
                    setTimeout(() => mapCtrl?.triggerReveal(), 120);
                }
            } catch (err) {
                console.log("Failed to initialize Leaflet map:", err);
                mapCtrl?.finish();
            }
        }, 260);
    } else {
        window.MapDotMatrix?.getOrCreate(photoMapEl)?.finish();
        photoMapEl.style.display = 'none';
        renderPills();
    }
}

function renderLightboxFaces(photoPath) {
    elements.lightboxFacesList.innerHTML = '<div class="spinner" style="width:20px;height:20px;border-width:2px;"></div>';
    
    // Determine if current lightbox item is a video
    const ext = photoPath.split('.').pop().toLowerCase();
    const isVideo = ['mp4', 'mov', 'm4v', 'hevc'].includes(ext);
    
    // Update heading
    const heading = document.getElementById('lightbox-people-heading');
    if (heading) {
        heading.innerHTML = `<i data-lucide="users"></i> People in this ${isVideo ? 'Video' : 'Photo'}`;
        lucide.createIcons({ nodes: [heading] });
    }
    
    fetch(`/api/photo/faces/${encodeURIComponent(photoPath)}`)
        .then(res => res.json())
        .then(faces => {
            const section = elements.lightboxFacesList.closest('.sidebar-section');
            if (!faces || faces.length === 0) {
                if (section) section.style.display = 'block';
                elements.lightboxFacesList.innerHTML = '<div style="color: var(--text-muted); font-size: 13px; font-style: italic; padding: 4px 0;">No people detected</div>';
            } else {
                if (section) section.style.display = 'block';
                elements.lightboxFacesList.innerHTML = '';
                faces.forEach((face, index) => {
                    const wrapper = document.createElement('div');
                    wrapper.className = 'face-crop-item-wrapper';
                    wrapper.style.animation = `fadeIn 0.3s ease-out ${index * 0.05}s both`;
                
                // For videos: use the person's cover face photo (their profile pic)
                // For photos: use the individual face crop from this specific photo
                const cropSrc = isVideo && face.cover_face_id
                    ? `/api/photo/crop/${face.cover_face_id}`
                    : `/api/photo/crop/${face.face_id}`;
                
                const isCover = (face.face_id === face.cover_face_id);
                const starStyle = isCover ? 'style="fill: #f59e0b; stroke: #f59e0b;"' : '';
                const starTitle = isCover ? 'Current cover photo' : 'Set as cover photo';
                
                // For videos: hide the star/cover button (not meaningful without a valid crop)
                const coverBtnHtml = isVideo ? '' : `
                        <button class="face-cover-btn btn-icon" ${starStyle} title="${starTitle}" data-face-id="${face.face_id}" data-person-id="${face.person_id}" style="width: 26px; height: 26px; border-radius: 50%; padding: 0; background: transparent;">
                            <i data-lucide="star" style="width: 14px; height: 14px;"></i>
                        </button>`;
                
                wrapper.innerHTML = `
                    <div class="face-crop-item">
                        <div class="face-crop-circle" title="Click to view all ${isVideo ? 'videos' : 'photos'}, double click to retag">
                            <img src="${cropSrc}" alt="Person photo">
                        </div>
                        <span class="face-crop-name" title="Double click to retag">${face.person_name}</span>
                    </div>
                    <div class="face-crop-actions" style="display: flex; gap: 4px; align-items: center;">
                        ${coverBtnHtml}
                        <button class="face-retag-btn btn-icon" title="Retag this person" data-face-id="${face.face_id}" style="width: 26px; height: 26px; border-radius: 50%; padding: 0; background: transparent;">
                            <i data-lucide="user-cog" style="width: 14px; height: 14px;"></i>
                        </button>
                        <button class="face-delete-btn btn-icon" title="Remove person tag" data-face-id="${face.face_id}" style="width: 26px; height: 26px; border-radius: 50%; padding: 0; background: transparent; color: var(--error-color);">
                            <i data-lucide="x" style="width: 14px; height: 14px;"></i>
                        </button>
                    </div>
                `;
                
                // Clicking filters by this person
                wrapper.querySelector('.face-crop-circle').addEventListener('click', (e) => {
                    if (e.detail === 1) {
                        state.clickTimeout = setTimeout(() => {
                            closeLightbox();
                            state.filters.people = [face.person_id];
                            applyFilters();
                        }, 250);
                    }
                });
                
                // Double click triggers individual face retag prompt
                wrapper.querySelector('.face-crop-circle').addEventListener('dblclick', () => {
                    clearTimeout(state.clickTimeout);
                    editFaceTagPrompt(face.face_id, face.person_name, photoPath);
                });
                
                wrapper.querySelector('.face-crop-name').addEventListener('dblclick', () => {
                    editFaceTagPrompt(face.face_id, face.person_name, photoPath);
                });
                
                // Set cover trigger (photos only)
                const coverBtn = wrapper.querySelector('.face-cover-btn');
                if (coverBtn) {
                    coverBtn.addEventListener('click', (e) => {
                        e.stopPropagation();
                        setPersonCoverFace(face.person_id, face.face_id, photoPath);
                    });
                }
                
                // Retag trigger
                wrapper.querySelector('.face-retag-btn').addEventListener('click', (e) => {
                    e.stopPropagation();
                    editFaceTagPrompt(face.face_id, face.person_name, photoPath);
                });
                
                // Delete face trigger
                wrapper.querySelector('.face-delete-btn').addEventListener('click', async (e) => {
                    e.stopPropagation();
                    if (await appConfirm(`Remove ${face.person_name} from this ${isVideo ? 'video' : 'photo'}?`)) {
                        deleteFaceLabel(face.face_id, photoPath);
                    }
                });
                
                elements.lightboxFacesList.appendChild(wrapper);
                });
                lucide.createIcons();
            }
        })
        .catch(e => {
            elements.lightboxFacesList.innerHTML = `<p style="font-size:12.5px;color:var(--error-color);">Error loading people</p>`;
        });
}

function renderLightboxAlbums(photoPath) {
    elements.lightboxAlbumsList.innerHTML = '';
    
    // Query albums mapping for this photo path
    const matchedAlbums = state.albums.filter(album => {
        // Match through photo listings in albums list loaded initially
        // Wait, it is safer to fetch it or check state.albums details
        // To avoid roundtrips, we can fetch all mappings or we can just fetch specifically
        // Actually, we can get list of albums this photo belongs to by comparing path
        // Since state.albums contains photos count, it doesn't list paths. Let's make a quick fetch.
        return false;
    });
    
    // Let's implement a fetch route if we want accurate details, or we can queries from albums list
    // Actually, we can search state.albums since we don't have paths there. Let's fetch!
    fetch(`/api/photos?albums=`) // No, let's fetch list of albums specifically for this photo path:
    // Better: we can check backend albums endpoint.
    // Wait, let's just make it simple: let the backend return the list of albums for this photo.
    // Since we didn't write an endpoint for that, we can simply fetch `/api/albums` and we can
    // query or filter. Wait, a simpler way is to query `/api/albums` and when adding/removing, 
    // we keep track of mappings in a simpler local state if possible, or fetch.
    // Let's call `/api/albums` and list the ones matching this photo.
    // Since we want virtual albums list in lightbox, let's make a call to a small helper in backend:
    // Let's check which albums contain this photo.
    // We can fetch `/api/albums` and then check mapping. Or we can just fetch and render.
    // Let's check: we didn't add a specific endpoint to list albums by photo, but we can do a call:
    // Let's fetch all albums and check.
    // Wait, let's look at the database. In backend, we can query album names for this photo in a query.
    // We don't have a direct endpoint for albums-by-photo, but we can query `/api/albums` and find out.
    // Actually, we can fetch `/api/albums` and then on the backend we can return album listings.
    // Wait! Let's write a small API call in app.py to get albums for a photo, OR we can query `/api/albums` and in our Javascript we can fetch them.
    // Let's check if we can query them:
    fetch('/api/albums')
        .then(res => res.json())
        .then(allAlbums => {
            state.albums = allAlbums;
            populateAlbumDropdowns();
            
            // To find which albums contain this photo:
            // Since we can query `/api/photos` filter by album, that's one way, but it's too slow.
            // A simpler way: let's query the backend with a fetch.
            // Wait, we can fetch `/api/photos?albums=${a.id}` for each, or we can just list them.
            // Let's write a small endpoint in `app.py` or check if we can just fetch `/api/albums` and filter on backend.
            // Actually, in `app.py` we can write a quick endpoint if needed, but since we already created `app.py`, 
            // is there another way? Yes! We can query:
            // Let's see: `album_photos` has `album_id` and `photo_path`.
            // We can just add a quick helper endpoint to fetch albums for a photo.
            // Wait! Did we write an endpoint for that? No. But we can fetch `/api/albums` and check.
            // Wait, let's edit `app.py` to add `@app.route('/api/photo/albums/<path:photo_path>')`
            // Let's do that! That is extremely clean and reliable.
            // But wait, can we do it without changing `app.py`? We can query `/api/albums` and in the backend it lists album info.
            // Let's add the endpoint to `app.py` in a separate edit, or just write the JS fetching.
            // Let's look at how we can edit `app.py` later. For now, in JS, let's request the photo albums:
            fetch(`/api/albums`)
                .then(res => res.json())
                .then(albums => {
                    // Let's query from backend:
                    // Wait, we can query:
                    fetch(`/api/photos?albums=`)
                    // Let's write the fetch to `/api/photo/albums/` which we will add to `app.py` in a moment!
                    // Path formatting:
                    const encodedPath = encodeURIComponent(photoPath);
                    fetch(`/api/photo/albums/${encodedPath}`)
                        .then(res => {
                            if (!res.ok) return [];
                            return res.json();
                        })
                        .then(matchedAlbums => {
                            if (!matchedAlbums || matchedAlbums.length === 0) {
                                elements.lightboxAlbumsList.innerHTML = '<p style="font-size:12.5px;color:var(--text-muted); animation: fadeIn 0.3s ease-out;">Not in any albums</p>';
                            } else {
                                elements.lightboxAlbumsList.innerHTML = '';
                                matchedAlbums.forEach((album, index) => {
                                    const chip = document.createElement('div');
                                    chip.className = 'album-chip';
                                    chip.style.animation = `fadeIn 0.3s ease-out ${index * 0.05}s both`;
                                    chip.innerHTML = `
                                        <span>${album.name}</span>
                                        <button title="Remove from album"><i data-lucide="x"></i></button>
                                    `;
                                
                                chip.querySelector('button').addEventListener('click', () => {
                                    removePhotoFromAlbum(album.id, photoPath);
                                });
                                
                                elements.lightboxAlbumsList.appendChild(chip);
                                });
                                lucide.createIcons();
                            }
                        })
                        .catch(() => {
                            elements.lightboxAlbumsList.innerHTML = '<p style="font-size:12.5px;color:var(--error-color);">Error loading albums</p>';
                        });
                })
                .catch(() => {
                    elements.lightboxAlbumsList.innerHTML = '<p style="font-size:12.5px;color:var(--error-color);">Error loading albums</p>';
                });
        })
        .catch(() => {
            elements.lightboxAlbumsList.innerHTML = '<p style="font-size:12.5px;color:var(--error-color);">Error loading albums</p>';
        });
}
// Filmstrip Logic
const filmstripToggleBtn = document.getElementById('lightbox-filmstrip-toggle');
if (filmstripToggleBtn) {
    filmstripToggleBtn.addEventListener('click', toggleFilmstrip);
}

function toggleFilmstrip() {
    const container = document.getElementById('lightbox-filmstrip-container');
    if (!container) return;
    
    if (container.classList.contains('hidden')) {
        container.classList.remove('hidden');
        updateFilmstripUI(true); // Jump to center when opened
    } else {
        container.classList.add('hidden');
    }
}

function initFilmstrip() {
    const container = document.getElementById('lightbox-filmstrip-container');
    if (!container) return;
    
    // Disconnect previous observer if it exists
    if (window.filmstripObserver) {
        window.filmstripObserver.disconnect();
    }
    
    container.innerHTML = '';
    
    // Create new Intersection Observer for lazy loading
    window.filmstripObserver = new IntersectionObserver((entries, observer) => {
        entries.forEach(entry => {
            if (entry.isIntersecting) {
                const img = entry.target;
                if (img.dataset.src) {
                    img.src = img.dataset.src;
                    img.removeAttribute('data-src');
                    observer.unobserve(img);
                }
            }
        });
    }, { root: container, rootMargin: '300px 0px' });
    
    state.lightboxPhotos.forEach((photo, index) => {
        const wrapper = document.createElement('div');
        wrapper.dataset.index = index;
        wrapper.style.height = '60px';
        wrapper.style.minWidth = '40px';
        wrapper.style.position = 'relative';
        wrapper.style.cursor = 'pointer';
        wrapper.style.flexShrink = '0';
        wrapper.style.borderRadius = '8px';
        wrapper.style.overflow = 'hidden';
        wrapper.style.border = index === state.lightboxIndex ? '2px solid white' : '2px solid transparent';
        wrapper.style.opacity = index === state.lightboxIndex ? '1' : '0.5';
        wrapper.style.transition = 'all 0.2s';
        
        wrapper.onmouseover = () => { wrapper.style.opacity = '1'; };
        wrapper.onmouseout = () => { if (parseInt(wrapper.dataset.index) !== state.lightboxIndex) wrapper.style.opacity = '0.5'; };
        
        wrapper.addEventListener('click', () => {
            if (state.lightboxIndex === index) return; // ignore if already active
            state.lightboxIndex = index;
            if (typeof renderLightboxPhoto === 'function') renderLightboxPhoto();
            updateFilmstripUI();
        });
        
        const thumb = document.createElement('img');
        // Lazy load the thumbnail image
        thumb.dataset.src = `/api/photo/thumbnail/${encodeURIComponent(photo.path)}?s=${photo.size || 0}`;
        thumb.src = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7'; // 1x1 placeholder
        thumb.style.height = '100%';
        thumb.style.width = 'auto'; // natural aspect ratio
        thumb.style.objectFit = 'cover';
        thumb.style.display = 'block';
        
        wrapper.appendChild(thumb);
        window.filmstripObserver.observe(thumb);
        
        if (photo.type === 'video' || photo.path.match(/\.(mp4|mov|avi|mkv|webm)$/i)) {
            const playIcon = document.createElement('div');
            playIcon.className = 'filmstrip-play-badge';
            playIcon.innerHTML = '<i data-lucide="play" style="fill: white; width: 14px; height: 14px; color: white;"></i>';
            playIcon.style.position = 'absolute';
            playIcon.style.top = '50%';
            playIcon.style.left = '50%';
            playIcon.style.transform = 'translate(-50%, -50%)';
            playIcon.style.background = 'rgba(0,0,0,0.5)';
            playIcon.style.borderRadius = '50%';
            playIcon.style.padding = '6px';
            playIcon.style.display = 'flex';
            playIcon.style.justifyContent = 'center';
            playIcon.style.alignItems = 'center';
            playIcon.style.backdropFilter = 'blur(4px)';
            wrapper.appendChild(playIcon);
        }
        
        container.appendChild(wrapper);
    });
    
    if (window.lucide) {
        lucide.createIcons({root: container});
    }
    
    updateFilmstripUI(true);
}

function updateFilmstripUI(instant = false) {
    const container = document.getElementById('lightbox-filmstrip-container');
    if (!container) return;
    
    const children = container.children;
    for (let i = 0; i < children.length; i++) {
        const wrapper = children[i];
        if (i === state.lightboxIndex) {
            wrapper.style.border = '2px solid white';
            wrapper.style.opacity = '1';
        } else {
            wrapper.style.border = '2px solid transparent';
            wrapper.style.opacity = '0.5';
        }
    }
    
    if (!container.classList.contains('hidden')) {
        const selected = container.children[state.lightboxIndex];
        if (selected) {
            selected.scrollIntoView({ behavior: instant ? 'auto' : 'smooth', inline: 'center', block: 'nearest' });
        }
    }
}


