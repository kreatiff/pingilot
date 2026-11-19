module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    let indirect = 0;

    const match = document.title.match(/^\((\d+)\)\s*/);
    if (match) {
      direct = Ferdium.safeParseInt(match[1]);
    } else {
      const unreadBadges = document.querySelectorAll(
        '#pane-side [aria-label*="unread" i], #pane-side [data-testid="icon-unread-count"]'
      );
      for (const el of unreadBadges) {
        const text = (el.textContent || '').trim();
        const count = Ferdium.safeParseInt(text);
        if (count > 0) {
          direct += count;
        } else {
          indirect += 1;
        }
      }
    }

    Ferdium.setBadge(direct, indirect);
  };

  Ferdium.loop(getMessages);
};
