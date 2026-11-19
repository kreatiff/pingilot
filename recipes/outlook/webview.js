module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const inboxItem = document.querySelector('[role="treeitem"][data-folder-name="inbox" i], [role="treeitem"][title^="Inbox" i]');
    if (inboxItem) {
      const countEl = inboxItem.querySelector('span[aria-label*="unread" i], span:last-child');
      if (countEl) {
        direct = Ferdium.safeParseInt(countEl.textContent);
      }
    }
    Ferdium.setBadge(direct, 0);
  };

  Ferdium.loop(getMessages);
};
