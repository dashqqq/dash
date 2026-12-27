// The links of a page, as [address, words, whether the site says that it is a file]. Reads only.
(() => {
    const MOST = 3000, WORDS = 200;
    const seen = new Set(), found = [];
    for (const link of document.querySelectorAll('a[href], area[href]')) {
        if (found.length >= MOST) break;
        let url;
        try {
            url = new URL(link.getAttribute('href'), document.baseURI);
        } catch {
            continue;
        }
        if (url.protocol !== 'https:' && url.protocol !== 'http:') continue;
        url.hash = '';
        if (url.href.length > 4000 || seen.has(url.href)) continue;
        seen.add(url.href);
        const picture = link.querySelector('img');
        const words = (link.textContent || '').trim() || link.title || (picture && picture.alt) || '';
        found.push([url.href, words.replace(/\s+/g, ' ').slice(0, WORDS), link.hasAttribute('download')]);
    }
    // The page may have replaced this function, and then it can say anything.
    const text = JSON.stringify(found);
    return typeof text === 'string' && text.length < 64000000 ? text : null;
})()
