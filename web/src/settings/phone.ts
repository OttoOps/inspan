const phone = typeof window.matchMedia === "function" ? window.matchMedia("(max-width: 699px)") : null;

export const isPhone = () => phone?.matches ?? false;

export function watchPhone(changed: () => void) {
  phone?.addEventListener("change", changed);
  return () => phone?.removeEventListener("change", changed);
}
