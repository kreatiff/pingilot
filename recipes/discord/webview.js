module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const mentionBadges = document.querySelectorAll('[class*="numberBadge"], [class*="mentionsBadge"]');
    for (const el of mentionBadges) {
      direct += Ferdium.safeParseInt(el.textContent);
    }

    const indirect = document.querySelectorAll('[class*="unreadPill"], [class*="unread-"][class*="modeUnread"]').length;
    if (direct === 0) {
      const match = document.title.match(/^\((\d+)\)\s*/);
      if (match) {
        direct = Ferdium.safeParseInt(match[1]);
      }
    }

    Ferdium.setBadge(direct, indirect);
  };

  Ferdium.loop(getMessages);
};
