// Runs in a world of its own: the page can neither see nor call any of this.
// Tells dash when the user begins or stops to watch a video, and reads three average colors
// from it when dash asks. It also tells when any video plays, for saving it.
(() => {
    if (globalThis.dashGlow) return dashGlow.report(true);
    const WIDTH = 16, HEIGHT = 9;
    // Whoever only passes over a preview has gone on by then.
    const SETTLES = 2000;
    // What a site plays by itself while the pointer is there, and what it is paid for.
    const PREVIEW = 'a[href], button, ytd-video-preview, #inline-preview-player, [role=link], '
        + '[class*=preview i], [id*=preview i], [class*=thumbnail i], [id*=thumbnail i]';
    const AD = '.ad-showing, .ad-interrupting, ytd-ad-slot-renderer, [id^=google_ads], '
        + '[class*=advert i], [id*=advert i], [class*=sponsor i], [id*=masthead-ad i]';
    // Videos that could not be read, with the source that failed.
    const failed = new WeakMap();
    let told = null, context = null, film = null, timer = 0;
    // The video that may be the one, and since when.
    let candidate = null, since = 0;

    // How much of it is in view, if it plays and can be read.
    const seen = video => {
        if (video.paused || video.ended || video.readyState < 2 || video.mediaKeys) return 0;
        const box = video.getBoundingClientRect();
        const width = Math.min(box.right, innerWidth) - Math.max(box.left, 0);
        const height = Math.min(box.bottom, innerHeight) - Math.max(box.top, 0);
        return width >= 200 && height >= 110 ? width * height : 0;
    };
    // Whether something around it that is not much larger is of this kind. What holds half the
    // page says nothing about one video in it.
    const inside = (video, kinds) => {
        const box = video.getBoundingClientRect();
        const most = box.width * box.height * 2;
        for (let at = video; at; at = at.parentElement ?? at.getRootNode().host) {
            const { width, height } = at.getBoundingClientRect();
            if (width * height > most) return false;
            if (at.matches(kinds)) return true;
        }
        return false;
    };
    // The user watches it: it is a large part of the page and neither a preview nor an ad.
    // Without sound it must be larger still, and not one of those that only decorate.
    const watched = (video, area) => {
        const part = area / (innerWidth * innerHeight);
        const silent = video.muted || video.volume === 0;
        if (part < (silent ? 0.25 : 0.12)) return false;
        if (silent && video.loop && !video.controls) return false;
        return !inside(video, PREVIEW) && !inside(video, AD);
    };
    const largest = fits => {
        if (document.hidden) return null;
        let best = null, size = 0;
        for (const video of document.querySelectorAll('video')) {
            const area = seen(video);
            if (area > size && fits(video, area)) [best, size] = [video, area];
        }
        return best;
    };
    const readable = video => failed.get(video) !== video.currentSrc;
    const current = () => largest((video, area) => readable(video) && watched(video, area));
    const report = again => {
        const any = largest(() => true)?.currentSrc ?? null;
        if (any !== null && (any !== film || again)) BINDING('film');
        film = any;
        const now = current();
        if (now !== candidate) [candidate, since] = [now, performance.now()];
        clearTimeout(timer);
        const wait = since + SETTLES - performance.now();
        if (now && wait > 0) timer = setTimeout(report, wait);
        const plays = now !== null && wait <= 0;
        if (plays === told && !again) return;
        told = plays;
        BINDING(plays ? 'plays' : 'stopped');
    };
    // An ad may begin in the player of the film without any of the events below.
    const look = () => { if (film !== null) report(); };
    setInterval(look, 1000);
    // Tells when a playing video is scrolled in or out of view.
    const scrolled = new IntersectionObserver(() => report(), { threshold: [0, 0.3, 0.7] });
    const changed = event => {
        if (!(event.target instanceof HTMLVideoElement)) return;
        if (event.target.paused) scrolled.unobserve(event.target);
        else scrolled.observe(event.target);
        report();
    };
    for (const name of ['playing', 'pause', 'ended', 'emptied', 'volumechange'])
        document.addEventListener(name, changed, { capture: true, passive: true });
    document.addEventListener('visibilitychange', () => report());
    for (const video of document.querySelectorAll('video'))
        if (!video.paused) scrolled.observe(video);

    const average = (pixels, left, right, bottom) => {
        const sum = [0, 0, 0];
        for (let y = 0; y < bottom; y++)
            for (let x = left; x < right; x++)
                for (let part = 0; part < 3; part++) sum[part] += pixels[(y * WIDTH + x) * 4 + part];
        return sum.map(total => Math.round(total / ((right - left) * bottom)));
    };
    const read = () => {
        const video = current();
        if (!video || video !== candidate) return null;
        try {
            context ??= new OffscreenCanvas(WIDTH, HEIGHT).getContext('2d', {
                alpha: false,
                willReadFrequently: true,
            });
            context.drawImage(video, 0, 0, WIDTH, HEIGHT);
            const { data } = context.getImageData(0, 0, WIDTH, HEIGHT);
            return [average(data, 0, 5, HEIGHT), average(data, 0, WIDTH, 3), average(data, 11, WIDTH, HEIGHT)];
        } catch {
            // Another site's video. Never tried again, and the canvas is spoiled.
            failed.set(video, video.currentSrc);
            context = null;
            report();
            return null;
        }
    };
    globalThis.dashGlow = { report, read };
    report(true);
})()
