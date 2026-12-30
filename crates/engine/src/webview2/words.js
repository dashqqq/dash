// The few words that are selected on the page, for "Find in page". Nothing from a field: what
// somebody types, and above all a password, is not taken anywhere.
(() => {
    const field = it => it && (it.isContentEditable || /^(input|textarea|select)$/.test(it.localName));
    const above = node => node && (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement);
    let holder = document.activeElement;
    while (holder && holder.shadowRoot && holder.shadowRoot.activeElement) holder = holder.shadowRoot.activeElement;
    const selection = getSelection();
    if (field(holder) || !selection || selection.isCollapsed) return null;
    if (field(above(selection.anchorNode)) || field(above(selection.focusNode))) return null;
    return selection.toString().slice(0, 400);
})()
