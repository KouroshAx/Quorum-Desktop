import { useMemo, useState } from "react";
import { Clock, Search, X } from "lucide-react";
import { EMOJI_CATEGORIES, getRecentEmojis, recordRecentEmoji, searchEmojis, type EmojiItem } from "../emojiData";

export function EmojiPicker({ onPick, onClose }: { onPick: (emoji: string) => void; onClose: () => void }) {
  const [recent, setRecent] = useState<EmojiItem[]>(() => getRecentEmojis());
  const [tab, setTab] = useState<string>(() => (getRecentEmojis().length > 0 ? "recent" : EMOJI_CATEGORIES[0].id));
  const [query, setQuery] = useState("");
  const [hovered, setHovered] = useState<EmojiItem | null>(null);

  const activeCategory = EMOJI_CATEGORIES.find((c) => c.id === tab) ?? EMOJI_CATEGORIES[0];
  const results = useMemo(() => (query.trim() ? searchEmojis(query, 120) : null), [query]);
  const items = results ?? (tab === "recent" ? recent : activeCategory.items);

  const pick = (item: EmojiItem) => {
    recordRecentEmoji(item.e);
    setRecent(getRecentEmojis());
    onPick(item.e);
  };

  return (
    <>
      <div className="menu-scrim" onMouseDown={onClose} />
      <div className="emoji-picker" role="dialog" aria-label="Emoji">
        <div className="emoji-search">
          <Search size={14} />
          <input
            type="text"
            value={query}
            placeholder="Search emojis…"
            autoFocus
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") { e.stopPropagation(); onClose(); }
              else if (e.key === "Enter" && items.length > 0) { e.preventDefault(); pick(items[0]); }
            }}
          />
          {query && (
            <button type="button" className="icon-btn emoji-clear" aria-label="Clear search" onClick={() => setQuery("")}>
              <X size={13} />
            </button>
          )}
        </div>
        {!results && (
          <div className="emoji-tabs">
            {recent.length > 0 && (
              <button
                type="button"
                className={tab === "recent" ? "active" : ""}
                onClick={() => setTab("recent")}
                title="Recently used"
              >
                <Clock size={16} />
              </button>
            )}
            {EMOJI_CATEGORIES.map((c) => (
              <button
                key={c.id}
                type="button"
                className={tab === c.id ? "active" : ""}
                onClick={() => setTab(c.id)}
                title={c.label}
              >
                {c.icon}
              </button>
            ))}
          </div>
        )}
        <div className="emoji-cat-label">
          {results ? (results.length ? `Results (${results.length})` : "No matching emojis")
            : tab === "recent" ? "Recently used" : activeCategory.label}
        </div>
        <div className="emoji-grid">
          {items.map((item) => (
            <button
              key={item.e}
              type="button"
              title={item.n ? `:${item.n}:` : item.e}
              onMouseEnter={() => setHovered(item)}
              onClick={() => pick(item)}
            >
              {item.e}
            </button>
          ))}
        </div>
        <div className="emoji-foot">
          {hovered ? (
            <>
              <span className="emoji-foot-glyph">{hovered.e}</span>
              <span className="emoji-foot-name">{hovered.n ? `:${hovered.n}:` : ""}</span>
            </>
          ) : (
            <span className="emoji-foot-name">{activeCategory.label}</span>
          )}
        </div>
      </div>
    </>
  );
}
