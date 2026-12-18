function loadPhotos(silent = false, pathToAnimateIn = null) {
    const filters = {
        ...state.filters,
        sort: state.sortBy,
        archived: state.currentView === 'archive',
        favorites: state.currentView === 'favorites',
        smart: localStorage.getItem('smart-search-mode') !== 'false'
    };
    
    if (!silent) {
        const viewKey = state.currentView || 'photos';
        if (window.PredictiveSkeleton) {
            elements.photosGrid.innerHTML = window.PredictiveSkeleton.buildHTML(viewKey, [12, 8, 15], true);
        }
    }
    
    return API.getPhotos(filters)
        .then(data => {
            if (state.filters.customPaths) {
                const pathSet = new Set(state.filters.customPaths);
                data = data.filter(p => pathSet.has(p.path));
            }
            
            if (state.currentView === 'archive' && window.currentArchiveCategory && window.currentArchiveCategory !== 'all') {
                data = data.filter(p => {
                    const fname = (p.filename || '').toLowerCase();
                    const fpath = (p.path || '').toLowerCase();
                    const cat = window.currentArchiveCategory;
                    
                    if (cat === 'screenshots') {
                        return fname.includes('screenshot') || fname.includes('screen shot') || fname.includes('screen_shot') || fpath.includes('screenshot') || fpath.includes('screen shot') || fpath.includes('screen_shot');
                    } else if (cat === 'videos') {
                        return ['.mp4','.mov','.avi','.mkv','.webm','mp4','mov','avi','mkv','webm'].includes((p.file_type || '').toLowerCase());
                    } else if (cat === 'downloads') {
                        return fpath.includes('download') || fpath.includes('saved') || fpath.includes('reddit') || fpath.includes('whatsapp') || fpath.includes('snapchat') || fpath.includes('instagram');
                    } else if (cat === 'documents') {
                        return fpath.includes('document') || fpath.includes('receipt') || fpath.includes('scan') || fpath.includes('invoice') || fname.includes('doc') || fname.includes('scan') || fname.includes('receipt');
                    }
                    return true;
                });
            }
            state.photos = data;
            state.lightboxPhotos = [...data];
            
            if (state.filters.search && data.length > 0 && data.some(p => p.is_strict_match !== undefined)) {
                const strict = data.filter(p => p.is_strict_match);
                const fuzzy = data.filter(p => !p.is_strict_match);
                
                elements.photosGrid.innerHTML = '';
                
                if (strict.length > 0) {
                    const strictContainer = document.createElement('div');
                    elements.photosGrid.appendChild(strictContainer);
                    renderPhotosGrid(strict, strictContainer);
                }
                
                if (fuzzy.length > 0) {
                    const divider = document.createElement('div');
                    divider.className = 'search-divider';
                    divider.innerHTML = `
                        <div style="display: flex; align-items: center; gap: 12px; margin: 32px 0 16px 0; opacity: 0.7;">
                            <hr style="flex-grow: 1; border: none; border-top: 1px solid var(--border-color);">
                            <span style="font-size: 13px; font-weight: 600; color: var(--text-muted); text-transform: uppercase; letter-spacing: 0.5px;">Similar / Fuzzy Matches</span>
                            <hr style="flex-grow: 1; border: none; border-top: 1px solid var(--border-color);">
                        </div>
                    `;
                    elements.photosGrid.appendChild(divider);
                    
                    const fuzzyContainer = document.createElement('div');
                    elements.photosGrid.appendChild(fuzzyContainer);
                    renderPhotosGrid(fuzzy, fuzzyContainer);
                }
            } else {
                renderPhotosGrid(data);
            }
        })
        .catch(err => {
            elements.photosGrid.innerHTML = window.renderEmptyStateHTML({
                icon: 'alert-triangle',
                title: 'Could not load photos',
                description: 'The backend server may still be starting or disconnected.',
                ctaLabel: 'Retry loading photos',
                ctaOnclick: 'loadPhotos(true)'
            });
            lucide.createIcons();
        });
}

// Justified Grid Layout Algorithm
window.applyJustifiedLayout = function(gridEl, targetHeight = 180) {

    const containerWidth = gridEl.clientWidth;
    if (containerWidth === 0) return; // Hidden or not fully rendered
    
    const gap = 2; // Matches our CSS tight grid gap
    const cards = Array.from(gridEl.querySelectorAll('.photo-card'));
    if (cards.length === 0) return;
    
    let currentRow = [];
    let currentAspectRatioSum = 0;
    
    cards.forEach(card => {
        let ar = parseFloat(card.dataset.ar) || 1;
        if (ar > 3) ar = 3;
        if (ar < 0.3) ar = 0.3;
        
        currentRow.push({ card, ar });
        currentAspectRatioSum += ar;
        
        const estimatedWidth = (targetHeight * currentAspectRatioSum) + (gap * (currentRow.length - 1));
        
        if (estimatedWidth >= containerWidth) {
            const exactHeight = (containerWidth - gap * (currentRow.length - 1)) / currentAspectRatioSum;
            
            currentRow.forEach(item => {
                item.card.style.width = (exactHeight * item.ar) + 'px';
                item.card.style.height = exactHeight + 'px';
                item.card.style.flexGrow = '0';
                item.card.style.flexBasis = 'auto';
            });
            
            currentRow = [];
            currentAspectRatioSum = 0;
        }
    });
    
    // Last row (don't stretch to full width, keep target height)
    if (currentRow.length > 0) {
        currentRow.forEach(item => {
            item.card.style.width = (targetHeight * item.ar) + 'px';
            item.card.style.height = targetHeight + 'px';
            item.card.style.flexGrow = '0';
            item.card.style.flexBasis = 'auto';
        });
    }
}

// Resize Observer for responsive grid
let gridResizeObserver = null;
function setupGridResizeObserver() {
    if (gridResizeObserver) {
        gridResizeObserver.disconnect();
    }
    let resizeTimeout;
    gridResizeObserver = new ResizeObserver(entries => {
        if (document.body.classList.contains('square-grid-mode')) return;
        
        clearTimeout(resizeTimeout);
        resizeTimeout = setTimeout(() => {
            const targetHeight = parseInt(localStorage.getItem('grid-thumbnail-size')) || 180;
            const grids = document.querySelectorAll('.photos-grid');
            grids.forEach(grid => {
                if (grid.offsetParent !== null) { // is visible
                    window.applyJustifiedLayout(grid, targetHeight);
                }
            });
        }, 100);
    });
    
    const root = document.getElementById('photos-grid-root');
    if (root) gridResizeObserver.observe(root);
}

// Format date into human readable group headers
function formatGroupDate(dateStr) {
    if (!dateStr || dateStr === 'Undated') return 'Undated';
    try {
        const parts = dateStr.split('-');
        const dateObj = new Date(parts[0], parts[1] - 1, parts[2]);
        const today = new Date();
        const yesterday = new Date(today);
        yesterday.setDate(yesterday.getDate() - 1);
        
        let mainText = '';
        let subText = '';
        
        if (dateObj.toDateString() === today.toDateString()) {
            mainText = 'Today';
            subText = '/ ' + dateObj.toLocaleDateString('en-US', { weekday: 'long' });
        } else if (dateObj.toDateString() === yesterday.toDateString()) {
            mainText = 'Yesterday';
            subText = '/ ' + dateObj.toLocaleDateString('en-US', { weekday: 'long' });
        } else {
            const mainOpts = { month: 'long', day: 'numeric' };
            if (dateObj.getFullYear() !== today.getFullYear()) {
                mainOpts.year = 'numeric';
            }
            mainText = dateObj.toLocaleDateString('en-US', mainOpts);
            subText = '/ ' + dateObj.toLocaleDateString('en-US', { weekday: 'long' });
        }
        
        return `<span style="font-weight: 500; color: var(--text-main); font-size: 16px; letter-spacing: -0.2px;">${mainText}</span> <span style="font-weight: 400; color: var(--text-muted); font-size: 16px; margin-left: 2px;">${subText}</span>`;
    } catch(e) {
        return dateStr;
    }
}

// Grid Height Pre-calculation for Virtualization
function calculateGridHeight(photos, containerWidth, targetHeight = 180) {
    if (!photos || photos.length === 0) return 0;
    const gap = 2;
    let totalHeight = 0;
    let currentRow = [];
    let currentAspectRatioSum = 0;
    
    for (let i = 0; i < photos.length; i++) {
        const photo = photos[i];
        let ar = (photo.width && photo.height) ? (photo.width / photo.height) : 1;
        if (ar > 3) ar = 3;
        if (ar < 0.3) ar = 0.3;
        
        currentRow.push(ar);
        currentAspectRatioSum += ar;
        
        const estimatedWidth = (targetHeight * currentAspectRatioSum) + (gap * (currentRow.length - 1));
        
        if (estimatedWidth >= containerWidth) {
            const exactHeight = (containerWidth - gap * (currentRow.length - 1)) / currentAspectRatioSum;
            totalHeight += exactHeight + gap;
            currentRow = [];
            currentAspectRatioSum = 0;
        }
    }
    
    if (currentRow.length > 0) {
        totalHeight += targetHeight + gap;
    }
    
    return Math.max(0, totalHeight - gap);
}

function calculateSquareGridHeight(photosCount, containerWidth, targetHeight) {
    const gap = 2;
    const columns = Math.floor((containerWidth + gap) / (targetHeight + gap));
    const maxCols = Math.max(1, columns);
    const rows = Math.ceil(photosCount / maxCols);
    return (rows * targetHeight) + ((rows - 1) * gap);
}


window.gridExpandedStacks = window.gridExpandedStacks || new Set();

function hexToBinaryString(hex) {
    let bin = '';
    for (let i = 0; i < hex.length; i++) {
        bin += parseInt(hex[i], 16).toString(2).padStart(4, '0');
    }
    return bin;
}

function getHammingDistance(hash1, hash2) {
    if (!hash1 || !hash2 || hash1.length !== hash2.length) return 999;
    const b1 = hexToBinaryString(hash1);
    const b2 = hexToBinaryString(hash2);
    let dist = 0;
    for (let i = 0; i < b1.length; i++) {
        if (b1[i] !== b2[i]) dist++;
    }
    return dist;
}

function buildVisibleItems(photosList) {
    const items = [];
    let currentStack = [];
    
    for (let i = 0; i < photosList.length; i++) {
        const p = photosList[i];
        if (currentStack.length === 0) {
            currentStack.push(p);
        } else {
            const prev = currentStack[currentStack.length - 1];
            // Compare timestamps
            const t1 = prev.date_taken ? new Date(prev.date_taken.replace(' ', 'T')).getTime() : NaN;
            const t2 = p.date_taken ? new Date(p.date_taken.replace(' ', 'T')).getTime() : NaN;
            
            // Compare visual similarity if hashes exist
            let isVisualMatch = true;
            if (prev.hash && p.hash) {
                isVisualMatch = getHammingDistance(prev.hash, p.hash) <= 15;
            }
            
            if (!isNaN(t1) && !isNaN(t2) && Math.abs(t1 - t2) <= 3000 && isVisualMatch) {
                currentStack.push(p);
            } else {
                pushStack(currentStack, items);
                currentStack = [p];
            }
        }
    }
    if (currentStack.length > 0) {
        pushStack(currentStack, items);
    }
    return items;
}

function pushStack(stack, items) {
    if (stack.length > 1) {
        const stackId = 'stack-' + stack[0].path;
        if (window.gridExpandedStacks.has(stackId)) {
            for (let i = 0; i < stack.length; i++) {
                const p = {...stack[i]}; 
                p.isExpandedStackMember = true;
                if (i === stack.length - 1) p.expandedStackId = stackId; // last item
                items.push(p);
            }
        } else {
            const p = {...stack[0]};
            p.isStackCover = true;
            p.stackId = stackId;
            p.stackCount = stack.length;
            items.push(p);
        }
    } else {
        items.push(stack[0]);
    }
}

// Render Photos Grouped by Date (True Virtualization)
function renderPhotosGrid(photos, targetContainer = elements.photosGrid) {
    const scrollParent = targetContainer.closest('.view-panel') || document.documentElement;
    const currentScroll = scrollParent.scrollTop;

    if (!photos || photos.length === 0) {
        const hasFilters = typeof hasAnyActiveFilter === 'function' && hasAnyActiveFilter();
        targetContainer.innerHTML = window.renderEmptyStateHTML({
            icon: 'image-off',
            title: hasFilters ? 'No matching photos' : 'Your photo grid is empty',
            description: hasFilters
                ? 'No items matched the active search query or filters. Clear your filters to view your library.'
                : 'Scan a local photo folder in Settings to populate your library.',
            ctaLabel: hasFilters ? 'Clear all filters' : 'Open scan settings',
            ctaOnclick: hasFilters
                ? "document.getElementById('clear-filters-btn')?.click(); if (typeof clearSearch === 'function') clearSearch();"
                : "if (typeof switchView === 'function') switchView('settings');"
        });
        lucide.createIcons();
        return;
    }
    
    targetContainer.style.minHeight = targetContainer.scrollHeight + 'px';
    targetContainer.innerHTML = '';
    
    if (targetContainer._renderObserver) {
        targetContainer._renderObserver.disconnect();
    }
    if (targetContainer._prefetchObserver) {
        targetContainer._prefetchObserver.disconnect();
    }
    
    const groups = {};
    const groupLocations = {};
    photos.forEach(photo => {
        let dateKey = 'Undated';
        if (photo.date_taken) {
            dateKey = photo.date_taken.split(' ')[0];
        }
        if (!groups[dateKey]) {
            groups[dateKey] = [];
            groupLocations[dateKey] = new Set();
        }
        groups[dateKey].push(photo);
        if (photo.place_name) {
            groupLocations[dateKey].add(photo.place_name);
        }
    });
    
    const keys = Object.keys(groups);
    if (state.sortBy.includes('desc')) {
        keys.sort((a, b) => b.localeCompare(a));
    } else {
        keys.sort((a, b) => a.localeCompare(b));
    }

    if (window.PredictiveSkeleton) {
        const snapKey = window.PredictiveSkeleton.inferKey(targetContainer);
        window.PredictiveSkeleton.saveSnapshot(snapKey, groups, keys);
    }
    
    const containerWidth = targetContainer.clientWidth || window.innerWidth;
    const targetHeight = parseInt(localStorage.getItem('grid-thumbnail-size')) || 180;
    const isSquare = document.body.classList.contains('square-grid-mode');
    
    const fragment = document.createDocumentFragment();
    
    function mountGrid(grid, dateKey) {
        const datePhotosRaw = groups[dateKey];
        if (!datePhotosRaw) return;
        
        const datePhotos = buildVisibleItems(datePhotosRaw);
        
        const frag = document.createDocumentFragment();
        datePhotos.forEach(photo => {
            const card = document.createElement('div');
            card.className = `photo-card ${state.selectedPhotos.has(photo.path) ? 'selected' : ''} ${photo.isExpandedStackMember ? 'expanded-stack-member' : ''}`;
            card.dataset.path = photo.path;
            
            const aspectRatio = (photo.width && photo.height) ? (photo.width / photo.height).toFixed(3) : 1;
            card.dataset.ar = aspectRatio;
            card.style.flexGrow = '0';
            
            card.draggable = true;
            card.addEventListener('dragstart', (e) => {
                e.dataTransfer.setData('text/plain', photo.path);
                e.dataTransfer.effectAllowed = 'copy';
            });
            
            const encodedPath = encodeURIComponent(photo.path);
            const ext = photo.path.split('.').pop().toLowerCase();
            const isVideo = ['mp4', 'mov', 'm4v', 'hevc'].includes(ext);
            
            let badgesHTML = '';
            if (isVideo) {
                badgesHTML += '<div class="video-badge"><i data-lucide="play"></i></div>';
            }
            if (photo.isStackCover) {
                badgesHTML += `
                    <div class="stack-badge stack-edge" data-stack-id="${photo.stackId}" style="position: absolute; top: 0; bottom: 0; right: 0; width: 28px; background: color-mix(in srgb, var(--accent-color) 70%, transparent); display: flex; flex-direction: column; align-items: center; justify-content: center; cursor: pointer; z-index: 10; border-left: 1px solid rgba(255, 255, 255, 0.2); backdrop-filter: blur(4px); color: white; gap: 4px;">
                        <i data-lucide="chevron-right" style="width: 18px; height: 18px;"></i>
                        <span style="font-size: 11px; font-weight: 600;">${photo.stackCount}</span>
                    </div>
                `;
            } else if (photo.expandedStackId) {
                badgesHTML += `
                    <div class="stack-badge expanded stack-edge" data-stack-id="${photo.expandedStackId}" style="position: absolute; top: 0; bottom: 0; right: 0; width: 28px; background: color-mix(in srgb, var(--accent-color) 70%, transparent); display: flex; align-items: center; justify-content: center; cursor: pointer; z-index: 10; border-left: 1px solid rgba(255, 255, 255, 0.2); backdrop-filter: blur(4px); color: white;">
                        <i data-lucide="chevron-left" style="width: 18px; height: 18px;"></i>
                    </div>
                `;
            }

            card.innerHTML = `
                <img src="/api/photo/thumbnail/${encodedPath}?s=${photo.size}" alt="${photo.filename}" width="${photo.width || 300}" height="${photo.height || 300}" loading="lazy" decoding="async">
                ${badgesHTML}
                <div class="photo-card-select-overlay">
                    <div class="select-checkbox"><i data-lucide="check"></i></div>
                </div>
                <div class="photo-card-badges">
                    ${photo.place_name ? '<div class="card-badge"><i data-lucide="map-pin"></i></div>' : ''}
                </div>
            `;
            card.setAttribute('tabindex', '0');
            card.setAttribute('role', 'button');
            card.setAttribute('aria-label', photo.filename || 'Photo');
            
            const stackBadge = card.querySelector('.stack-badge');
            if (stackBadge) {
                stackBadge.addEventListener('click', (e) => {
                    e.stopPropagation();
                    const sId = stackBadge.dataset.stackId;
                    if (window.gridExpandedStacks.has(sId)) {
                        window.gridExpandedStacks.delete(sId);
                    } else {
                        window.gridExpandedStacks.add(sId);
                    }
                    
                    const newVisible = buildVisibleItems(datePhotosRaw);
                    const expectedH = document.body.classList.contains('square-grid-mode')
                        ? calculateSquareGridHeight(newVisible.length, grid.clientWidth || window.innerWidth, parseInt(localStorage.getItem('grid-thumbnail-size')) || 180)
                        : calculateGridHeight(newVisible, grid.clientWidth || window.innerWidth, parseInt(localStorage.getItem('grid-thumbnail-size')) || 180);
                    
                    grid.style.height = expectedH + 'px';
                    grid.innerHTML = '';
                    mountGrid(grid, dateKey);
                });
            }

            card.addEventListener('click', (e) => {
                const selectBtn = card.querySelector('.photo-card-select-overlay');
                if (selectBtn && (selectBtn.contains(e.target) || e.ctrlKey || e.shiftKey)) {
                    e.stopPropagation();
                    togglePhotoSelection(photo.path, card, e);
                } else {
                    openLightbox(photo.path);
                }
            });
            card.addEventListener('keydown', (e) => {
                if (e.target !== card) return;
                if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    openLightbox(photo.path);
                }
            });
            
            if (window.PredictiveSkeleton) {
                window.PredictiveSkeleton.attachImageReveal(card, card.querySelector('img'));
            }
            frag.appendChild(card);
        });
        
        grid.appendChild(frag);
        
        // Render lucide icons for the newly added elements
        if (typeof lucide !== 'undefined') {
            lucide.createIcons();
        }
        
        if (!document.body.classList.contains('square-grid-mode')) {
            window.applyJustifiedLayout(grid, parseInt(localStorage.getItem('grid-thumbnail-size')) || 180);
        }
    }
    
    targetContainer._renderObserver = new IntersectionObserver((entries) => {
        entries.forEach(entry => {
            const gridEl = entry.target;
            const dateKey = gridEl.dataset.dateKey;
            
            if (entry.isIntersecting) {
                if (gridEl.innerHTML === '') {
                    mountGrid(gridEl, dateKey);
                }
            } else {
                gridEl.innerHTML = '';
            }
        });
    }, { rootMargin: '1000px' });

    // Predictive lookahead prefetcher: pre-warms upcoming thumbnails 2200px ahead of scroll
    if (!window._prefetchedThumbUrls) window._prefetchedThumbUrls = new Set();
    const prefetchQueue = [];
    let prefetchActive = 0;

    function pumpPrefetchQueue() {
        while (prefetchActive < 4 && prefetchQueue.length > 0) {
            const url = prefetchQueue.shift();
            if (!url || window._prefetchedThumbUrls.has(url)) continue;
            if (window._prefetchedThumbUrls.size > 600) {
                window._prefetchedThumbUrls.clear();
            }
            window._prefetchedThumbUrls.add(url);
            prefetchActive++;
            const preImg = new Image();
            const done = () => {
                prefetchActive--;
                pumpPrefetchQueue();
            };
            preImg.onload = done;
            preImg.onerror = done;
            preImg.src = url;
        }
    }

    targetContainer._prefetchObserver = new IntersectionObserver((entries) => {
        entries.forEach(entry => {
            if (!entry.isIntersecting) return;
            const dateKey = entry.target.dataset.dateKey;
            targetContainer._prefetchObserver.unobserve(entry.target);
            const raw = groups[dateKey];
            if (!raw) return;
            const items = buildVisibleItems(raw);
            items.forEach(photo => {
                const url = `/api/photo/thumbnail/${encodeURIComponent(photo.path)}?s=${photo.size}`;
                if (!window._prefetchedThumbUrls.has(url)) {
                    prefetchQueue.push(url);
                }
            });
        });
        pumpPrefetchQueue();
    }, { rootMargin: '2200px 0px' });
    
    keys.forEach(dateKey => {
        const datePhotosRaw = groups[dateKey];
        const datePhotos = buildVisibleItems(datePhotosRaw);
        const locations = Array.from(groupLocations[dateKey] || []);
        
        const expectedHeight = isSquare 
            ? calculateSquareGridHeight(datePhotos.length, containerWidth, targetHeight)
            : calculateGridHeight(datePhotos, containerWidth, targetHeight);
            
        const groupDiv = document.createElement('div');
        groupDiv.className = 'date-group';
        groupDiv.dataset.year = dateKey.split('-')[0];
        const monthPart = dateKey.split('-')[1];
        if (monthPart) groupDiv.dataset.month = monthPart;
        
        const header = document.createElement('div');
        header.className = 'date-group-header slim-header';
        
        let locHtml = '';
        if (locations.length > 0) {
            let locText = locations[0];
            if (locations.length > 1) locText += ` & ${locations.length - 1} more`;
            let dropdownItems = locations.map(loc => `<li data-loc="${loc}">${loc}</li>`).join('');
            locHtml = `
                <div class="location-dropdown-wrapper">
                    <span class="location-text">${locText} <i data-lucide="chevron-down" style="width: 14px; height: 14px; display: inline-block; vertical-align: middle;"></i></span>
                    <ul class="location-dropdown">${dropdownItems}</ul>
                </div>
            `;
        }

        header.innerHTML = `
            <div class="date-header-left">
                <span class="date-text">${formatGroupDate(dateKey)}</span>
                ${locHtml}
            </div>
            <div class="date-header-right"></div>
        `;
        
        const locWrapper = header.querySelector('.location-dropdown-wrapper');
        if (locWrapper) {
            const locText = locWrapper.querySelector('.location-text');
            const dropdown = locWrapper.querySelector('.location-dropdown');
            locText.addEventListener('click', (e) => {
                e.stopPropagation();
                dropdown.classList.toggle('show');
            });
            document.addEventListener('click', (e) => {
                if (!locWrapper.contains(e.target)) dropdown.classList.remove('show');
            });
            dropdown.querySelectorAll('li').forEach(li => {
                li.addEventListener('click', (e) => {
                    const loc = li.dataset.loc;
                    if (loc) {
                        if (state.filters.places.includes(loc)) {
                            state.filters.places = state.filters.places.filter(p => p !== loc);
                        } else {
                            state.filters.places.push(loc);
                        }
                        if (typeof applyFilters === 'function') {
                            applyFilters();
                        }
                    }
                    dropdown.classList.remove('show');
                });
            });
        }
        
        groupDiv.appendChild(header);
        
        const grid = document.createElement('div');
        grid.className = 'photos-grid';
        grid.dataset.dateKey = dateKey;
        grid.style.minHeight = expectedHeight + 'px';
        
        groupDiv.appendChild(grid);
        fragment.appendChild(groupDiv);
        
        targetContainer._renderObserver.observe(grid);
        if (targetContainer._prefetchObserver) {
            targetContainer._prefetchObserver.observe(grid);
        }
    });
    
    targetContainer.appendChild(fragment);
    
    // Create icons globally once for headers, then mountGrid handles internal ones if needed
    lucide.createIcons();
    
    setupGridResizeObserver();
    
    if (typeof generateTimelineItems === 'function') {
        generateTimelineItems();
    }
}

// Multiselect Selection Handlers
let lastSelectedPhotoPath = null;

function togglePhotoSelection(path, cardEl, event) {
    if (event && event.shiftKey && lastSelectedPhotoPath) {
        const allCards = Array.from(document.querySelectorAll('.photo-card'));
        const currentIndex = allCards.findIndex(c => c.dataset.path === path);
        const lastIndex = allCards.findIndex(c => c.dataset.path === lastSelectedPhotoPath);
        
        if (currentIndex !== -1 && lastIndex !== -1) {
            const start = Math.min(currentIndex, lastIndex);
            const end = Math.max(currentIndex, lastIndex);
            
            // For a shift-click range, we usually select all in range
            for (let i = start; i <= end; i++) {
                const cPath = allCards[i].dataset.path;
                state.selectedPhotos.add(cPath);
                allCards[i].classList.add('selected');
            }
            updateMultiselectBar();
            lastSelectedPhotoPath = path;
            
            // clear text selection if user accidentally selected text while shift-clicking
            window.getSelection().removeAllRanges();
            return;
        }
    }

    if (state.selectedPhotos.has(path)) {
        state.selectedPhotos.delete(path);
        cardEl.classList.remove('selected');
    } else {
        state.selectedPhotos.add(path);
        cardEl.classList.add('selected');
    }
    lastSelectedPhotoPath = path;
    
    updateMultiselectBar();
}

function updateMultiselectBar() {
    const count = state.selectedPhotos.size;
    if (count > 0) {
        elements.selectCount.innerText = `${count} selected`;
        elements.multiselectBar.classList.remove('hidden');
    } else {
        elements.multiselectBar.classList.add('hidden');
    }
}

function clearSelection() {
    state.selectedPhotos.clear();
    // Update all photo card rendering
    document.querySelectorAll('.photo-card.selected').forEach(card => {
        card.classList.remove('selected');
    });
    updateMultiselectBar();
}

// Load Albums
