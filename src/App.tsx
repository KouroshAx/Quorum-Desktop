import { useEffect } from "react";
import { AppProvider, useApp } from "./store";
import { Rail } from "./components/Rail";
import { ChannelTree } from "./components/ChannelTree";
import { FriendsPanel } from "./components/FriendsPanel";
import { OverlayBridge } from "./components/OverlayBridge";
import { Chat } from "./components/Chat";
import { Dock } from "./components/Dock";
import { ShareViewer } from "./components/ShareViewer";
import { Toasts } from "./components/Toasts";
import { TitleBar } from "./components/TitleBar";
import { isTauri } from "./api";
import { ConnectDialog } from "./components/ConnectDialog";
import { Splitter } from "./components/Splitter";
import { PokePill } from "./components/PokeBell";
import { UiProvider, useMenus, useUi } from "./ui";
import { useState } from "react";

function Shell() {
  const { state, bookmarks, actions } = useApp();
  const activeIcon = bookmarks.find((b) => b.id === state.activeBookmark)?.icon;
  const { rootMenu } = useMenus();
  const { showMenu } = useUi();
  const [firstRun, setFirstRun] = useState(false);

  // Browser preview / localhost demo: auto-connect to the fake server so screenshots work immediately.
  // Inside the real Tauri app, first launch with nothing saved opens "add a server".
  useEffect(() => {
    if (!isTauri) {
      if (state.conn === "disconnected") {
        actions.connect({
          address: "demo.quorum.local",
          nickname: "Kourosh",
          identity: "default",
        });
      }
      return;
    }
    if (bookmarks.length === 0 && state.conn === "disconnected") setFirstRun(true);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className={`shell${isTauri ? " has-titlebar" : ""}`}>
    {isTauri && <TitleBar />}
    <div className="app">
      <Rail />
      <div className="side">
        <div className="side-head" onContextMenu={(e) => state.snap ? showMenu(e, rootMenu()) : e.preventDefault()}>
          {activeIcon && <img className="side-head-icon" src={activeIcon} alt="" />}
          <span>{state.snap?.serverName ?? "Channels"}</span>
        </div>
        <div className="side-scroll"><ChannelTree /></div>
        <FriendsPanel />
        <Dock />
      </div>
      <OverlayBridge />
      <ShareViewer />
      <Chat />
      <Splitter />
      <PokePill />
      <Toasts />
      {firstRun && <ConnectDialog bookmark={null} onClose={() => setFirstRun(false)} />}
    </div>
    </div>
  );
}

export default function App() {
  return (
    <AppProvider>
      <UiProvider>
        <Shell />
      </UiProvider>
    </AppProvider>
  );
}
