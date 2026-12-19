'use strict';

const statusEl = document.getElementById('status');
const pairSection = document.getElementById('pair-section');
const unpairSection = document.getElementById('unpair-section');
const codeInput = document.getElementById('code');
const pairBtn = document.getElementById('pair-btn');
const unpairBtn = document.getElementById('unpair-btn');
const profileInput = document.getElementById('profile-name');
const saveProfileBtn = document.getElementById('save-profile');
const blockedInput = document.getElementById('blocked');
const saveBlockedBtn = document.getElementById('save-blocked');
const hostBlockedEl = document.getElementById('host-blocked');
const errorEl = document.getElementById('error');

function send(message) {
  return new Promise(resolve => chrome.runtime.sendMessage(message, resolve));
}

async function refresh() {
  const res = await send({ type: 'xcast_get_status' });
  if (!res) return;
  statusEl.textContent = res.authenticated
    ? `Paired (${res.clientId || 'connected'})`
    : `Not paired (${res.pairingStatus || 'disconnected'})`;
  pairSection.style.display = res.authenticated ? 'none' : 'block';
  unpairSection.style.display = res.authenticated ? 'block' : 'none';
  if (profileInput && typeof res.profileName === 'string') {
    profileInput.value = res.profileName;
  }
  blockedInput.value = (res.localBlockedWebsites || []).join('\n');
  hostBlockedEl.textContent = (res.hostBlockedWebsites || []).length
    ? `Host / Enterprise blocked: ${res.hostBlockedWebsites.join(', ')}`
    : 'No host/enterprise blocked websites configured.';
  errorEl.textContent = res.lastPairingError || '';
}

pairBtn.addEventListener('click', async () => {
  errorEl.textContent = '';
  const code = codeInput.value.trim();
  const profile = profileInput ? profileInput.value.trim() : '';
  const res = await send({
    type: 'xcast_pair',
    code,
    label: 'Chrome',
    ...(profile ? { profile } : {}),
  });
  if (!res?.ok) {
    errorEl.textContent = res?.error || 'Pairing failed';
  } else {
    codeInput.value = '';
  }
  await refresh();
});

unpairBtn.addEventListener('click', async () => {
  await send({ type: 'xcast_unpair' });
  await refresh();
});

if (saveProfileBtn && profileInput) {
  saveProfileBtn.addEventListener('click', async () => {
    errorEl.textContent = '';
    await send({ type: 'xcast_set_profile_name', profileName: profileInput.value.trim() });
    await refresh();
  });
}

saveBlockedBtn.addEventListener('click', async () => {
  errorEl.textContent = '';
  const lines = blockedInput.value.split(/[\n,]+/).map(s => s.trim()).filter(Boolean);
  await send({ type: 'xcast_set_blocked_websites', blockedWebsites: lines });
  await refresh();
});

refresh();
