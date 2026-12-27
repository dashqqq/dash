// What a page shows, as a plain tree for the Markdown converter: ["p",{},"text",["b",{},"more"]].
// Reads only. Never what was typed into a field, and nothing that is hidden.
//
// "careful" is for an agent, which would believe what a person cannot see. It leaves out text
// that is there but not readable, and descriptions that only a program gets.
((selected, careful) => {
    const MOST = 200000, DEEPEST = 100, LETTERS = 8000000;
    const LEFT_OUT = new Set(['script', 'style', 'noscript', 'template', 'svg', 'iframe', 'object',
        'embed', 'canvas', 'video', 'audio', 'input', 'textarea', 'select', 'button', 'dialog',
        'head', 'link', 'meta', 'title']);
    const INLINE = new Set(['a', 'abbr', 'b', 'br', 'cite', 'code', 'del', 'em', 'i', 'img', 'ins',
        'kbd', 'label', 'mark', 'q', 's', 'samp', 'small', 'span', 'strong', 'sub', 'sup', 'time',
        'u', 'var', 'wbr', 'font']);
    const KEPT = ['class', 'role', 'colspan', 'rowspan', 'start', 'alt', 'alttext'];
    const PLAIN = ['class', 'role', 'colspan', 'rowspan', 'start'];
    let nodes = 0, letters = 0;

    const channels = color => (color.match(/[\d.]+/g) || []).map(Number);
    // Transparent, tiny, moved away, or in the color of what is behind it.
    const unreadable = (node, style) => {
        if (Number(style.opacity) < 0.1 || parseFloat(style.fontSize) < 5) return true;
        const box = node.getBoundingClientRect();
        if (box.right + scrollX < 0 || box.bottom + scrollY < 0) return true;
        const cut = /hidden|clip/.test(style.overflow) && style.display !== 'inline';
        if (cut && (box.width < 3 || box.height < 3) && node.textContent.trim()) return true;
        if (/inset\((?:50|[6-9]\d|100)%/.test(style.clipPath) || /rect\((0|1)px, (0|1)px/.test(style.clip)) return true;
        if (![...node.childNodes].some(child => child.nodeType === Node.TEXT_NODE && child.data.trim())) return false;
        const ink = channels(style.color);
        if (ink.length === 4 && ink[3] < 0.1) return true;
        let behind = [255, 255, 255];
        for (let at = node; at; at = at.parentElement) {
            const its = getComputedStyle(at);
            if (its.backgroundImage !== 'none') return false;
            const color = channels(its.backgroundColor);
            if (color.length === 3 || color[3] > 0.9) {
                behind = color;
                break;
            }
        }
        return ink.slice(0, 3).every((part, index) => Math.abs(part - behind[index]) < 12);
    };

    const range = selected && getSelection().rangeCount ? getSelection().getRangeAt(0) : null;
    if (selected && (!range || range.collapsed)) return null;

    const text = node => {
        let value = node.data;
        if (range) {
            const end = node === range.endContainer ? range.endOffset : value.length;
            value = value.slice(node === range.startContainer ? range.startOffset : 0, end);
        }
        letters += value.length;
        return letters > LETTERS ? null : value;
    };
    const walk = (node, depth) => {
        if (++nodes > MOST || (range && !range.intersectsNode(node))) return null;
        if (node.nodeType === Node.TEXT_NODE) return text(node);
        if (node.nodeType !== Node.ELEMENT_NODE) return null;
        const tag = node.localName;
        if (LEFT_OUT.has(tag)) return null;
        const style = getComputedStyle(node);
        // Contents have no box of their own, but are shown.
        if (style.display === 'none' || (style.visibility !== 'visible' && !node.children.length))
            return null;
        if (careful && unreadable(node, style)) return null;
        if (node.isContentEditable && !range && node.localName !== 'body') return null;
        const has = {};
        for (const name of careful ? PLAIN : KEPT) {
            const value = node.getAttribute(name);
            if (value) has[name] = value.slice(0, 1000);
        }
        if (tag === 'a' && typeof node.href === 'string') has.href = node.href.slice(0, 4000);
        if (tag === 'img') has.src = String(node.currentSrc || node.src).slice(0, 4000);
        if (INLINE.has(tag) && tag !== 'img' && tag !== 'br' &&
            /^(block|flex|grid|table|list-item)/.test(style.display)) has.block = '1';
        const out = [tag, has];
        if (depth >= DEEPEST) {
            out.push(node.textContent.slice(0, 10000));
            return out;
        }
        const children = node.shadowRoot ? node.shadowRoot.childNodes
            : tag === 'slot' && node.assignedNodes().length ? node.assignedNodes()
            : node.childNodes;
        for (const child of children) {
            const seen = walk(child, depth + 1);
            if (seen !== null) out.push(seen);
        }
        return out;
    };

    let root = document.body;
    if (range) {
        const at = range.commonAncestorContainer;
        root = at.nodeType === Node.ELEMENT_NODE ? at : at.parentElement;
        // Part of a table, list or program is one as well.
        root = root && (root.closest('pre') ||
            (root.matches('thead, tbody, tfoot, tr') && root.closest('table')) || root);
    }
    const tree = root && walk(root, 0);
    // The page may have replaced this function, and then it can say anything.
    const said = tree && JSON.stringify(tree);
    return typeof said === 'string' && said.length < 64000000 ? said : null;
})(SELECTED, CAREFUL)
