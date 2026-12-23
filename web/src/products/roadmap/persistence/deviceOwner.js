// The holder authorized for device reads, without granting session authority: this document's server answer or the
// shell's restored bound replica, never a cached face.
export function deviceOwner() {
  return (typeof window === 'undefined' ? null : window.wmDeviceConfirmation?.owner) ?? null;
}

// An authoritative answer about who holds this device.
export function confirmDeviceOwner(userId) {
  const owner = userId ?? null;
  window.wmDeviceConfirmation = { owner };
  return owner;
}
