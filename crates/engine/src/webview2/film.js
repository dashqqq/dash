// Runs in a world of its own, where the page has no influence. Finds the video that the user
// most likely means, and where it comes from.
(() => {
    let best = null, size = 0;
    for (const video of document.querySelectorAll('video')) {
        const { width, height } = video.getBoundingClientRect();
        const begun = !video.paused || video.currentTime > 0;
        if (video.readyState < 1 || !begun || width < 200 || height < 110) continue;
        if (width * height > size) [best, size] = [video, width * height];
    }
    if (!best) return null;
    const isList = url => /^https?:[^?#]+\.(m3u8|mpd)([?#]|$)/i.test(url);
    const isWeb = /^https?:/i.test(best.currentSrc);
    const asked = performance.getEntriesByType('resource').map(entry => entry.name);
    // The newest first. A page without reloads can have played others before.
    const lists = asked.filter(isList).reverse();
    if (isList(best.currentSrc)) lists.unshift(best.currentSrc);
    return {
        file: isWeb && !isList(best.currentSrc) ? best.currentSrc : null,
        lists: [...new Set(lists)].slice(0, 12),
        seconds: Number.isFinite(best.duration) ? best.duration : 0,
        live: best.duration === Infinity,
        locked: best.mediaKeys !== null,
    };
})()
