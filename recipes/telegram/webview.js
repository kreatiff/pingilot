module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    let indirect = 0;
    const unreadNodes = document.querySelectorAll('.chatlist .unread, .dialog-subtitle-badge');
    for (const el of unreadNodes) {
      const count = Ferdium.safeParseInt(el.textContent);
      const muted = el.classList.contains('is-muted') || Boolean(el.closest('.is-muted'));
      if (muted) {
        indirect += count > 0 ? count : 1;
      } else {
        direct += count;
      }
    }
    Ferdium.setBadge(direct, indirect);
  };

  Ferdium.loop(getMessages);
};
