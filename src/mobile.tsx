/* -------------------------------------------------------------------------- */
/* Android shell: compact header, bottom navigation, full-screen search.      */
/* The desktop rail and window controls never render here.                    */
/* -------------------------------------------------------------------------- */

import { useEffect, useState, type ReactNode } from "react";
import { artwork } from "./artwork";
import { Icon, type IconName, type SearchItem } from "./ui";

export type MobileNavItem = { id: string; label: string; icon: IconName };

export function MobileChrome({
  items,
  active,
  onNavigate,
  searchItems,
  title,
  onBack,
  onProfile,
  searchQuery,
  searchOpen: searchOpenProp,
  onSearchQuery,
  onSearchOpen,
  children,
}: {
  items: MobileNavItem[];
  active: string;
  onNavigate: (id: string) => void;
  searchItems: SearchItem[];
  title: string;
  onBack?: () => void;
  onProfile: () => void;
  /** Optional controlled search state, owned by the shell so Back can reopen a search. */
  searchQuery?: string;
  searchOpen?: boolean;
  onSearchQuery?: (value: string) => void;
  onSearchOpen?: (open: boolean) => void;
  children: ReactNode;
}) {
  const [openState, setOpenState] = useState(false);
  const [queryState, setQueryState] = useState("");
  const searchOpen = searchOpenProp ?? openState;
  const query = searchQuery ?? queryState;
  const setSearchOpen = onSearchOpen ?? setOpenState;
  const setQuery = onSearchQuery ?? setQueryState;

  useEffect(() => {
    if (!searchOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setSearchOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [searchOpen, setSearchOpen]);

  const results = query.trim()
    ? searchItems
        .filter((i) => `${i.title} ${i.subtitle}`.toLowerCase().includes(query.trim().toLowerCase()))
        .slice(0, 30)
    : [];

  function pick(item: SearchItem) {
    // The shell saves the open search on the page being left, so Back returns
    // to the same results; the new page starts with the search closed.
    item.onSelect();
    setSearchOpen(false);
    setQuery("");
  }

  return (
    <div className="mf-m">
      <header className="mf-m-header">
        {onBack ? (
          <button className="mf-m-btn" onClick={onBack} aria-label="Go back">
            <Icon name="back" size={20} />
          </button>
        ) : (
          <button className="mf-m-btn mf-m-btn-mark" onClick={() => onNavigate("home")} aria-label="MoonFros home">
            M
          </button>
        )}
        <div className="mf-m-titles">
          <span className="mf-m-kicker">MOONFROS</span>
          <span className="mf-m-title">{title}</span>
        </div>
        <div className="mf-m-actions">
          <button className="mf-m-btn" onClick={() => setSearchOpen(true)} aria-label="Search">
            <Icon name="search" size={20} />
          </button>
          <button className="mf-m-btn" onClick={onProfile} aria-label="Profile and settings">
            <Icon name="user" size={20} />
          </button>
        </div>
      </header>

      <main className="mf-m-main">{children}</main>

      <nav className="mf-m-nav" aria-label="Main">
        {items.map((item) => (
          <button
            key={item.id}
            className={active === item.id ? "on" : ""}
            onClick={() => onNavigate(item.id)}
            aria-current={active === item.id ? "page" : undefined}
          >
            <Icon name={item.icon} size={21} />
            <span>{item.label}</span>
          </button>
        ))}
      </nav>

      {searchOpen && (
        <div className="mf-m-search" role="dialog" aria-modal="true" aria-label="Search">
          <div className="mf-m-search-bar">
            <button className="mf-m-btn" onClick={() => setSearchOpen(false)} aria-label="Close search">
              <Icon name="back" size={20} />
            </button>
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search titles and episodes"
              aria-label="Search titles and episodes"
              enterKeyHint="search"
            />
          </div>
          <div className="mf-m-search-list">
            {!query.trim() && <p className="mf-m-note">Type a title, an episode or a file name.</p>}
            {query.trim() && results.length === 0 && <p className="mf-m-note">No matches in the library.</p>}
            {results.map((r) => (
              <button key={r.key} className="mf-m-result" onClick={() => pick(r)}>
                <span className="mf-m-result-art">
                  {r.image && <img src={artwork(r.image) ?? undefined} alt="" referrerPolicy="no-referrer" />}
                </span>
                <span className="mf-m-result-text">
                  <span className="mf-m-result-title">{r.title}</span>
                  <span className="mf-m-result-sub">{r.subtitle}</span>
                </span>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
