// Each workspace URL is a real document, including routes still served by Next.
export function usePathname() {
  return window.location.pathname;
}

export function useSearchParams() {
  return new URLSearchParams(window.location.search);
}

export function useParams() {
  const [, org, section] = window.location.pathname.split("/");
  return { org, ds: section === "settings" ? undefined : section };
}

// A document navigation already refreshes its data. Some shared controls call
// push followed by refresh in the same turn to invalidate Next's route cache.
let navigating = false;
window.addEventListener("pageshow", () => {
  navigating = false;
});
const router = {
  push(href: string) {
    navigating = true;
    window.location.assign(href);
  },
  replace(href: string) {
    navigating = true;
    window.location.replace(href);
  },
  refresh() {
    if (!navigating) window.location.reload();
  },
  prefetch() {
    // Document navigations load their destination when the user follows the link.
  },
  back() {
    window.history.back();
  },
};

export function useRouter() {
  return router;
}
