((site, name, password, agreed) => {
    // The engine may have gone on to another page since dash looked.
    if (location.origin !== site) return 'moved';
    const shown = field => !field.disabled && !field.readOnly && field.getClientRects().length > 0
        && getComputedStyle(field).visibility !== 'hidden' && getComputedStyle(field).opacity !== '0';
    const fields = [...document.querySelectorAll('input')].filter(shown);
    const kind = field => (field.getAttribute('autocomplete') || '').toLowerCase();
    const secrets = fields.filter(field => field.type === 'password' && !kind(field).includes('new-password'));
    const secret = secrets.find(field => kind(field).includes('current-password')) || secrets[0];
    const names = fields.filter(field => ['text', 'email', 'tel'].includes(field.type));
    const put = (field, text) => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, text);
        field.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertReplacementText' }));
        field.dispatchEvent(new Event('change', { bubbles: true }));
    };
    // Where the form of a field says that it sends. Fields named like a function of the form
    // would hide that function, so it is taken from the prototype.
    const problem = field => {
        if (!field.form) return '';
        const read = Element.prototype.getAttribute;
        const buttons = [...document.querySelectorAll('[formaction]')].filter(it => it.form === field.form);
        const goes = [read.call(field.form, 'action'), ...buttons.map(it => read.call(it, 'formaction'))]
            .filter(Boolean).map(it => new URL(it, document.baseURI))
            .filter(it => it.origin !== location.origin && it.protocol !== 'javascript:');
        if (goes.some(it => it.protocol !== 'https:')) return 'readable';
        const others = [...new Set(goes.map(it => it.host))].join(', ');
        return others && others !== agreed ? 'elsewhere ' + others : '';
    };
    if (secret) {
        const why = problem(secret);
        if (why) return why;
        const before = names.filter(field => field.form === secret.form
            && field.compareDocumentPosition(secret) & Node.DOCUMENT_POSITION_FOLLOWING);
        if (name && before.length) put(before[before.length - 1], name);
        put(secret, password);
        return 'password';
    }
    // Some sites ask for the name first.
    const first = names.find(field => kind(field).includes('username'))
        || names.find(field => field.type === 'email');
    if (!first || !name) return 'none';
    const why = problem(first);
    if (why) return why;
    put(first, name);
    return 'name';
})