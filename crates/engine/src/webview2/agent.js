// What an agent may ask about a page. Runs in a world of its own, where the page cannot
// change what these functions do. It reads, scrolls and moves the focus. It never clicks.
(() => {
    if (globalThis.dashAgent) return;
    const MOST = 150, LONGEST = 120;
    const PARTS = 'a[href], button, input, select, textarea, summary, label, [onclick], '
        + '[contenteditable=""], [contenteditable=true], [role=button], [role=link], [role=checkbox], '
        + '[role=radio], [role=tab], [role=menuitem], [role=switch], [role=option], [role=combobox], '
        + '[role=textbox], [role=searchbox]';
    const numbers = new WeakMap(), items = new Map();
    let last = 0;

    // A field can be named like a property of its form, and hides it then. These cannot be hidden.
    const own = (type, name) => {
        const { get } = Object.getOwnPropertyDescriptor(type.prototype, name);
        return node => get.call(node);
    };
    const run = (type, name) => (node, ...given) => type.prototype[name].apply(node, given);
    const nameOf = own(Element, 'localName'), shadow = own(Element, 'shadowRoot');
    const textOf = own(HTMLElement, 'innerText'), editable = own(HTMLElement, 'isContentEditable');
    const fits = run(Element, 'matches'), box = run(Element, 'getBoundingClientRect');
    const visible = run(Element, 'checkVisibility'), within = run(Element, 'querySelectorAll');
    const attribute = run(Element, 'getAttribute');
    const isHtml = node => node instanceof HTMLElement;
    const isEdited = node => isHtml(node) && editable(node);
    const parent = own(Node, 'parentElement'), fieldsOf = own(HTMLFormElement, 'elements');
    const actionOf = own(HTMLFormElement, 'action'), methodOf = own(HTMLFormElement, 'method');
    // Without an address of its own, a button says that it sends to its own page.
    const goes = (button, form) => button.hasAttribute('formaction') ? button.formAction : actionOf(form);

    const line = text => String(text || '').replace(/\s+/g, ' ').trim();
    const says = (node, name) => line(attribute(node, name));
    const seen = node => {
        const { width, height } = box(node);
        return width >= 3 && height >= 3
            && visible(node, { opacityProperty: true, visibilityProperty: true });
    };
    const isSecret = node => node instanceof HTMLInputElement && (node.type === 'password'
        || /password|one-time-code|cc-/.test(says(node, 'autocomplete')));
    const isText = node => node instanceof HTMLTextAreaElement || isEdited(node)
        || (node instanceof HTMLInputElement
            && ['text', 'search', 'url', 'tel', 'email', 'number', 'password'].includes(node.type));
    // Without what the field itself holds: a list inside its label would name all its entries.
    const beside = label => {
        const copy = label.cloneNode(true);
        for (const inside of copy.querySelectorAll('select, textarea, script, style')) inside.remove();
        return line(copy.textContent);
    };
    const labels = node => [...(node instanceof HTMLFormElement ? [] : node.labels || [])].map(beside).join(' ');
    // What can be read on it comes first. What only a program reads comes after.
    const names = node => [
        isEdited(node) || !isHtml(node) || node instanceof HTMLSelectElement ? '' : line(textOf(node)),
        node instanceof HTMLInputElement && ['submit', 'button', 'reset'].includes(node.type) ? line(node.value) : '',
        labels(node), says(node, 'placeholder'), says(node, 'aria-label'), says(node, 'title'),
        [...within(node, 'img[alt]')].map(image => says(image, 'alt')).join(' '),
        says(node, 'name'),
    ].filter(Boolean);
    const name = node => (names(node)[0] || '').slice(0, LONGEST);
    const kind = node => {
        if (node instanceof HTMLAnchorElement) return 'link';
        if (node instanceof HTMLSelectElement) return 'list';
        if (node instanceof HTMLInputElement && ['checkbox', 'radio', 'file'].includes(node.type)) return node.type;
        if (isText(node)) return 'field';
        return says(node, 'role') || 'button';
    };
    const value = node => {
        if (isSecret(node)) return node.value ? '(hidden)' : '';
        if (node instanceof HTMLSelectElement) return line(node.selectedOptions[0] && node.selectedOptions[0].text);
        if (node instanceof HTMLInputElement && ['checkbox', 'radio'].includes(node.type))
            return node.checked ? 'on' : 'off';
        if (isEdited(node)) return line(textOf(node)).slice(0, LONGEST);
        return isText(node) ? line(node.value).slice(0, LONGEST) : '';
    };
    const number = node => {
        if (!numbers.has(node)) {
            numbers.set(node, ++last);
            items.set(last, new WeakRef(node));
        }
        return numbers.get(node);
    };
    const get = at => {
        const node = items.get(at) && items.get(at).deref();
        return node && node.isConnected ? node : null;
    };
    const root = node => Node.prototype.getRootNode.call(node);
    const up = node => parent(node) || (root(node) instanceof ShadowRoot ? root(node).host : null);
    const holds = (outer, node) => {
        for (; node; node = up(node)) if (node === outer) return true;
        return false;
    };
    const under = (x, y) => {
        let found = document.elementFromPoint(x, y);
        while (found && shadow(found)) {
            const inside = shadow(found).elementFromPoint(x, y);
            if (!inside || inside === found) break;
            found = inside;
        }
        return found;
    };
    const all = function* (root) {
        for (const node of root.querySelectorAll('*')) {
            if (fits(node, PARTS)) yield node;
            if (shadow(node)) yield* all(shadow(node));
        }
    };

    // Everything that a click there could mean, judged by all that is around the place.
    const meaning = hit => {
        const out = { words: [], submit: false, download: false, file: false, frame: false, href: '',
            form: '', method: '', fields: [] };
        let form = null;
        for (let node = hit; node && node !== document.body; node = up(node)) {
            if (/^(iframe|frame|object|embed)$/.test(nameOf(node))) out.frame = true;
            if (!fits(node, PARTS)) continue;
            out.words.push(...names(node));
            const target = node instanceof HTMLLabelElement ? node.control : node;
            if (!target) continue;
            if (target !== node) out.words.push(...names(target));
            if (target instanceof HTMLInputElement && target.type === 'file') out.file = true;
            if (target instanceof HTMLAnchorElement) {
                out.href ||= target.href;
                out.download ||= target.hasAttribute('download');
            }
            const submits = (target instanceof HTMLButtonElement && target.type === 'submit')
                || (target instanceof HTMLInputElement && ['submit', 'image'].includes(target.type));
            if (submits && target.form) {
                out.submit = true;
                form = target.form;
                out.form = goes(target, form);
                out.method = target.formMethod || methodOf(form);
            }
        }
        let more = 0;
        for (const field of form ? fieldsOf(form) : []) {
            if (field.type === 'hidden' || !('value' in field) || field instanceof HTMLButtonElement
                || ['submit', 'image', 'button', 'reset'].includes(field.type)) continue;
            const held = value(field);
            if (!held || held === 'off') continue;
            if (out.fields.length < 8) out.fields.push([name(field), held]);
            else more++;
        }
        // The question must not look complete when it is not.
        if (more) out.fields.push(['', more + ' more']);
        out.words = out.words.join(' \n ').slice(0, 4000);
        return out;
    };

    globalThis.dashAgent = {
        find(words) {
            const wanted = line(words).toLowerCase().split(' ').filter(Boolean);
            const found = [];
            let more = 0;
            for (const node of all(document)) {
                if (node instanceof HTMLLabelElement && (!node.control || seen(node.control))) continue;
                if (!seen(node)) continue;
                const all = (names(node).join(' ') + ' ' + kind(node)).toLowerCase();
                if (!wanted.every(word => all.includes(word))) continue;
                if (found.length === MOST) {
                    more++;
                    continue;
                }
                const place = box(node);
                found.push({
                    number: number(node), kind: kind(node), name: name(node), value: value(node),
                    off: fits(node, ':disabled') || says(node, 'aria-disabled') === 'true',
                    near: place.bottom > 0 && place.top < innerHeight,
                });
            }
            return { found, more };
        },
        // Brings it into view and says what is there now.
        target(at) {
            const node = get(at);
            if (!node || !seen(node)) return null;
            const visibleBox = () => [...Element.prototype.getClientRects.call(node)]
                .find(box => box.width >= 3 && box.height >= 3);
            let place = visibleBox();
            if (!place || place.top < 0 || place.bottom > innerHeight) {
                Element.prototype.scrollIntoView.call(node, { block: 'center', inline: 'nearest', behavior: 'instant' });
                place = visibleBox();
            }
            if (!place) return null;
            const inside = (from, to, end) => Math.round((Math.max(from, 1) + Math.min(to, end - 1)) / 2);
            const x = inside(place.left, place.right, innerWidth), y = inside(place.top, place.bottom, innerHeight);
            const hit = under(x, y);
            const free = !!hit && (holds(node, hit) || (hit instanceof HTMLLabelElement && hit.control === node));
            return {
                x, y, left: place.left, top: place.top, width: place.width, height: place.height,
                name: name(node), kind: kind(node), secret: isSecret(node), text: isText(node),
                off: fits(node, ':disabled'), free, over: free || !hit ? '' : name(hit) || nameOf(hit),
                ...meaning(hit || node), url: location.href,
            };
        },
        // Puts the cursor there and marks what it holds, so that typing replaces it.
        focus(at) {
            const node = get(at);
            if (!node || !isText(node) || isSecret(node)) return false;
            node.focus();
            if (isEdited(node)) getSelection().selectAllChildren(node);
            else node.select();
            const root = node.getRootNode();
            return root.activeElement === node;
        },
        held(at) {
            const node = get(at);
            return node ? value(node) : '';
        },
        choose(at, words) {
            const node = get(at);
            if (!(node instanceof HTMLSelectElement) || node.disabled) return false;
            const wanted = line(words).toLowerCase();
            const options = [...node.options].filter(option => !option.disabled);
            const option = options.find(option => line(option.text).toLowerCase() === wanted)
                || options.find(option => line(option.text).toLowerCase().includes(wanted));
            if (!option) return false;
            node.value = option.value;
            for (const event of ['input', 'change']) node.dispatchEvent(new Event(event, { bubbles: true }));
            return true;
        },
        // What Enter would do now.
        enter() {
            let node = document.activeElement;
            while (node && shadow(node) && shadow(node).activeElement) node = shadow(node).activeElement;
            if (!node || node === document.body) return null;
            const form = node.form || null;
            const out = meaning(node);
            if (form) {
                const button = [...fieldsOf(form)].find(it => it.type === 'submit' || it.type === 'image');
                Object.assign(out, meaning(button || node));
                out.submit = true;
                out.form ||= actionOf(form);
                out.method ||= methodOf(form);
            }
            return { name: name(node), kind: kind(node), secret: isSecret(node), url: location.href, ...out };
        },
        scroll(part) {
            let node = under(innerWidth / 2, innerHeight / 2);
            const moves = it => it.scrollHeight > it.clientHeight + 4
                && /auto|scroll|overlay/.test(getComputedStyle(it).overflowY);
            while (node && !moves(node)) node = up(node);
            const it = node && node !== document.body ? node : document.scrollingElement || document.documentElement;
            it.scrollBy({ top: it.clientHeight * part, behavior: 'instant' });
            return [Math.round(it.scrollTop), it.clientHeight, it.scrollHeight];
        },
        has(words) {
            return !!document.body && line(document.body.innerText).toLowerCase().includes(line(words).toLowerCase());
        },
    };
})();
