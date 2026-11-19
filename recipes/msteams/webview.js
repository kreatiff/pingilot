module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const badges = document.querySelectorAll('.activity-badge, [data-tid="activity-badge"], [class*="badgeCount"]');
    for (const el of badges) {
      direct += Ferdium.safeParseInt(el.textContent);
    }

    if (direct === 0) {
      const match = document.title.match(/^\((\d+)\)\s*/);
      if (match) {
        direct = Ferdium.safeParseInt(match[1]);
      }
    }

    const indirect = document.querySelectorAll('[data-tid*="unread" i], .ts-unread-channel').length;
    Ferdium.setBadge(direct, indirect);
  };

  Ferdium.loop(getMessages);
};
