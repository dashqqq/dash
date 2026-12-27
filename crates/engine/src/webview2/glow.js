// Runs in a world of its own: the page can neither see nor call any of this.
// Tells dash when a large video starts or stops playing in view, and reads three
// average colors from it when dash asks.
(() => {
    if (globalThis.dashGlow) return dashGlow.report(true);
    const WIDTH = 16, HEIGHT = 9;
    // Videos that could not be read, with the source that failed.
    const failed = new WeakMap();
    let told = null, context = null;

    const usable = video => {
        if (video.paused || video.ended || video.readyState < 2 || video.mediaKeys) return 0;
        if (failed.get(video) === video.currentSrc) return 0;
        const box = video.getBoundingClientRect();
        const width = Math.min(box.right, innerWidth) - Math.max(box.left, 0);
        const height = Math.min(box.bottom, innerHeight) - Math.max(box.top, 0);
        return width >= 200 && height >= 110 ? width * height : 0;
    };
    const largest = () => {
        if (document.hidden) return null;
        let best = null, size = 0;
        for (const video of document.querySelectorAll('video')) {
            const area = usable(video);
            if (area > size) [best, size] = [video, area];
        }
        return best;
    };
    const report = again => {
        const plays = largest() !== null;
        if (plays === told && !again) return;
        told = plays;
        BINDING(plays ? 'plays' : 'stopped');
    };
    // Tells when a playing video is scrolled in or out of view.
    const scrolled = new IntersectionObserver(() => report(), { threshold: [0, 0.3, 0.7] });
    const changed = event => {
        if (!(event.target instanceof HTMLVideoElement)) return;
        if (event.type === 'playing') scrolled.observe(event.target);
        else scrolled.unobserve(event.target);
        report();
    };
    for (const name of ['playing', 'pause', 'ended', 'emptied'])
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
        const video = largest();
        if (!video) return null;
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
