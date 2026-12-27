// Notes which fields the user edits, so that dash can later ask whether anything
// typed here could be lost. Runs before the page's own scripts, in every frame.
//
// It never passes on what was typed. The only way to ask is an event whose name
// (EVENT_NAME below) is new each time dash starts, and the answer is yes or no.
// When something is unclear, the answer is yes.
(() => {
    const LONGEST = 20000;
    const TEXT_INPUTS = ['text', 'search', 'url', 'tel', 'email', 'password', 'number'];
    const originals = new WeakMap(); // what a field held before the first edit
    const edited = new Map(); // field -> what it held after the last edit
    let unclear = false;
    let typing = null; // a key went into this field, but nothing changed yet
    let latest = null; // the field that changed last, until the user goes on

    const isField = node =>
        node instanceof HTMLInputElement ||
        node instanceof HTMLTextAreaElement ||
        node instanceof HTMLSelectElement;
    const isText = node =>
        node instanceof HTMLTextAreaElement ||
        (node instanceof HTMLInputElement && TEXT_INPUTS.includes(node.type));

    // The field or editor that an event belongs to.
    const holder = event => {
        let node = event.composedPath()[0];
        if (!(node instanceof Element)) node = node && node.parentElement;
        if (!node) return null;
        if (isField(node)) return node;
        if (!node.isContentEditable) return null;
        while (node.parentElement && node.parentElement.isContentEditable) node = node.parentElement;
        return node;
    };

    // null means that it cannot be compared.
    const read = node => {
        if (node instanceof HTMLSelectElement)
            return [...node.options].map(option => (option.selected ? 1 : 0)).join('');
        if (isField(node))
            return node.type === 'checkbox' || node.type === 'radio' ? String(node.checked) : node.value;
        const text = node.textContent;
        return text.length <= LONGEST ? text : null;
    };
    const isBlank = node =>
        isField(node)
            ? (isText(node) || node.type === 'file') && node.value.trim() === ''
            : node.textContent.trim() === '' &&
              !node.querySelector('img, video, audio, canvas, svg, table, iframe, input, hr');

    const isSearch = node => {
        const says = name => (node.getAttribute(name) || '').trim().toLowerCase();
        if (says('type') === 'search' || says('role') === 'searchbox') return true;
        if (says('inputmode') === 'search' || says('enterkeyhint') === 'search') return true;
        if (node.closest('search, [role=search]')) return true;
        if (!(node instanceof HTMLInputElement) || !isText(node)) return false;
        return (
            /^(q|search([-_ ]?(query|term|text|box|input|field))?)$/.test(says('name')) ||
            /^search\b/.test(says('aria-label')) ||
            /^search\b/.test(says('placeholder'))
        );
    };

    const remember = node => {
        if (!originals.has(node)) originals.set(node, read(node));
    };

    // Looks at what happened since the last event. Called before the user's next
    // step, so whatever changed by itself was changed by the page.
    const settle = () => {
        if (typing) {
            // Many editors take the key and change their text themselves.
            const now = read(typing.node);
            if (now === null || now === typing.before) unclear = true;
            else edited.set(typing.node, now);
            typing = null;
        }
        if (latest) {
            // Some editors collect keys in a hidden field and empty it at once.
            // The text is then somewhere that cannot be seen from here.
            if (edited.get(latest) !== '' && isBlank(latest)) unclear = true;
            latest = null;
        }
    };

    const listen = (name, then) =>
        addEventListener(
            name,
            event => {
                if (!event.isTrusted || unclear) return;
                try {
                    then(event);
                } catch {
                    unclear = true;
                }
            },
            { capture: true, passive: true },
        );

    listen('pointerdown', settle);
    listen('focusin', event => {
        const node = holder(event);
        if (node) remember(node);
    });
    listen('keydown', event => {
        settle();
        const node = holder(event);
        const shortcut = (event.ctrlKey || event.metaKey) && !event.getModifierState('AltGraph');
        if (!node || shortcut || event.key.length !== 1) return;
        if (isField(node) && (!isText(node) || node.readOnly || node.disabled)) return;
        if (isSearch(node)) return;
        remember(node);
        typing = { node, before: read(node) };
    });
    listen('beforeinput', event => {
        const node = holder(event);
        if (node) remember(node);
    });
    for (const name of ['paste', 'drop'])
        listen(name, event => {
            settle();
            const node = holder(event);
            // A page that accepts dropped files may keep them anywhere.
            if (!node) unclear ||= name === 'drop';
            else if (!isSearch(node)) typing = { node, before: read(node) };
        });
    listen('input', event => {
        const node = holder(event);
        if (!node) {
            unclear = true;
            return;
        }
        if (typing && typing.node === node) typing = null;
        if (isSearch(node)) return;
        if (!originals.has(node)) {
            const known = isText(node) ? node.defaultValue : null;
            originals.set(node, known);
        }
        // Bold text or a pasted picture is an edit that comparing text would miss.
        if (!isField(node) && !/^(insertText|insertComp|insertLine|insertPara|delete|history)/.test(event.inputType))
            originals.set(node, null);
        const now = read(node);
        edited.set(node, now === null ? null : now.trim());
        latest = node;
    });

    // Middle click and Ctrl+click open links in the background.
    let aside = -Infinity;
    for (const name of ['click', 'auxclick'])
        addEventListener(
            name,
            event => {
                if (event.isTrusted) aside = event.button === 1 || event.ctrlKey ? event.timeStamp : -Infinity;
            },
            { capture: true, passive: true },
        );

    // Text that the engine put back after a reload or restart.
    const restored = () => {
        const entry = performance.getEntriesByType('navigation')[0];
        if (!entry || entry.type === 'navigate') return false;
        return [...document.querySelectorAll('input, textarea')].some(
            field =>
                field.type !== 'hidden' &&
                !isBlank(field) &&
                !isSearch(field) &&
                (isText(field)
                    ? field.value !== field.defaultValue
                    : field.checked !== field.defaultChecked),
        );
    };
    const changed = node => {
        if (isBlank(node)) return false;
        const original = originals.get(node);
        return original === null || original === undefined || read(node) !== original;
    };

    addEventListener('EVENT_NAME', event => {
        let answer = true;
        try {
            settle();
            answer = unclear || [...edited.keys()].some(changed) || restored();
        } catch {}
        event.detail.unsaved = answer;
        event.detail.aside = performance.now() - aside < 1500;
    });
})();
