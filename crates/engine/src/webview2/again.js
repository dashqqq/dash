// Runs in a world of its own: the page can neither see nor call any of this.
// Shows the last ten seconds of one video again, which the user has chosen before.
// Only while the user has it turned on. It never touches an ad.
(() => {
    if (globalThis.dashAgain) return dashAgain;
    const BACK = 10;
    const AD = '.ad-showing, .ad-interrupting, [class*=ad-playing i], [id^=google_ads]';
    // The video, and by what it is known: pages use one element for one film after the other.
    let video = null, known = null;
    // What is being shown again: where it stops, and whether it has begun.
    let shown = null, timer = 0;
    // Seeks and plays of this script, so that those of the user can be told apart.
    let seeks = null, plays = false, stops = false;

    const place = () => location.origin + location.pathname
        + (new URLSearchParams(location.search).get('v') ?? '');
    const isAd = it => it.closest(AD) !== null;
    const start = it => it.seekable.length ? it.seekable.start(0) : null;
    // Nothing, or why this one cannot be used.
    const unfit = it => {
        if (it.mediaKeys) return 'protected';
        if (it.readyState < 1) return 'loading';
        if (it.duration === Infinity) return 'live';
        if (!Number.isFinite(it.duration) || start(it) === null) return 'unseekable';
        return null;
    };
    const tell = (what, more = {}) => {
        BINDING(JSON.stringify({ what, at: video?.currentTime ?? 0, ...more }));
    };
    const quiet = () => {
        clearTimeout(timer);
        shown = null;
    };
    const events = ['timeupdate', 'pause', 'play', 'seeking', 'seeked', 'ratechange', 'ended',
        'emptied', 'encrypted'];
    const drop = why => {
        if (!video) return;
        quiet();
        for (const name of events) video.removeEventListener(name, changed, true);
        video = known = null;
        BINDING(JSON.stringify({ what: 'gone', why }));
    };
    // The same film in the same element. An ad in between is no other film.
    const same = () => {
        if (!video.isConnected || document.querySelector('video') === null) return 'removed';
        if (place() !== known.place) return 'another page';
        if (isAd(video)) return 'ad';
        const why = unfit(video);
        if (why) return why;
        if (Math.abs(video.duration - known.seconds) > 1) return 'another film';
        return null;
    };
    // Whether it can be used now. Whatever is not only for a moment ends all of it.
    const ready = () => {
        if (!video) return 'gone';
        const why = same();
        if (why && why !== 'ad' && why !== 'loading') drop(why);
        return why;
    };
    const reached = () => {
        if (!shown?.runs) return;
        const left = shown.to - video.currentTime;
        if (left <= 0.012) {
            const { from, to, asked } = shown;
            quiet();
            stops = true;
            video.pause();
            tell('shown', { from, to, over: video.currentTime - to, asked });
            return;
        }
        clearTimeout(timer);
        // Buffering takes no time of the film: then this only looks again.
        timer = setTimeout(reached, Math.max(1, left / video.playbackRate * 1000 - 6));
    };
    const changed = event => {
        if (event.target !== video) return;
        switch (event.type) {
            case 'timeupdate':
                return reached();
            case 'seeking':
                if (seeks !== null && Math.abs(video.currentTime - seeks) < 0.5) return;
                return quiet();
            case 'seeked':
                if (seeks === null || Math.abs(video.currentTime - seeks) >= 0.5) return;
                seeks = null;
                if (shown && !shown.runs) begin();
                return;
            case 'play':
                if (plays) plays = false;
                else quiet();
                return;
            case 'pause':
                if (stops) stops = false;
                else quiet();
                return;
            case 'ratechange':
                return reached();
            default:
                quiet();
                ready();
        }
    };
    const begin = () => {
        const mine = shown;
        // An ad may have come in the meantime.
        if (ready()) return quiet();
        mine.runs = true;
        plays = video.paused;
        video.play().then(() => { if (shown === mine) reached(); }, () => {
            plays = false;
            if (shown !== mine) return;
            const to = mine.to;
            quiet();
            if (!ready()) seek(to);
            tell('denied');
        });
    };
    const seek = to => {
        seeks = to;
        video.currentTime = to;
    };

    // The one that is meant: the only one that has begun and is of some size.
    const fits = () => [...document.querySelectorAll('video')].filter(it => {
        const { width, height } = it.getBoundingClientRect();
        return width >= 200 && height >= 110 && (!it.paused || it.currentTime > 0) && !it.ended;
    });
    const arm = () => {
        const all = fits();
        if (all.length !== 1) return all.length ? 'several' : 'none';
        const [it] = all;
        if (isAd(it)) return 'ad';
        const why = unfit(it);
        if (why) return why;
        if (it !== video) drop('another one');
        if (!video) for (const name of events) it.addEventListener(name, changed, true);
        quiet();
        video = it;
        known = { place: place(), seconds: it.duration };
        return null;
    };
    const again = () => {
        const why = ready();
        if (why) return why;
        const now = video.currentTime, first = start(video);
        if (shown) {
            // Once more the same.
            shown = { ...shown, runs: false, asked: performance.now() };
            clearTimeout(timer);
            if (!video.paused) { stops = true; video.pause(); }
            seek(shown.from);
            return null;
        }
        const from = Math.max(first, now - BACK);
        if (now - from < 0.05) return 'start';
        if (video.paused) shown = { from, to: now, runs: false, asked: performance.now() };
        seek(from);
        return null;
    };
    const toggle = () => {
        const why = ready();
        if (why) return why;
        quiet();
        if (video.paused) video.play().catch(() => tell('denied'));
        else video.pause();
        return null;
    };
    const state = () => {
        const it = video ?? document.querySelector('video');
        return it && {
            at: it.currentTime, paused: it.paused, rate: it.playbackRate, whole: it.duration,
            armed: video !== null, ad: isAd(it), ready: it.readyState, size: it.getBoundingClientRect().width,
            count: document.querySelectorAll('video').length, now: performance.now(),
            hidden: document.hidden, muted: it.muted,
        };
    };
    globalThis.dashAgain = { arm, again, toggle, state, stop: () => { drop('stopped'); return null; } };
    return dashAgain;
})()
