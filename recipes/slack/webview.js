module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const mentionBadges = document.querySelectorAll(
      '.p-channel_sidebar__badge, [data-qa="channel_sidebar_badge"], .c-mention_badge'
    );
    for (const badge of mentionBadges) {
      direct += Ferdium.safeParseInt(badge.textContent);
    }

    const indirect = document.querySelectorAll(
      '.p-channel_sidebar__channel--unread:not(.p-channel_sidebar__channel--muted)'
    ).length;

    if (direct === 0 && indirect === 0) {
      const match = document.title.match(/^\((\d+)\)\s*/);
      if (match) {
        direct = Ferdium.safeParseInt(match[1]);
      }
    }

    Ferdium.setBadge(direct, indirect);
  };

  Ferdium.loop(getMessages);
};
