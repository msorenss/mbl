import { Navigate, Route, Router, type RouteSectionProps } from "@solidjs/router";
import { type Component, type JSX, lazy, Show } from "solid-js";
import { AuthGuard } from "./components/AuthGuard";
import { Layout } from "./components/Layout";
import { StartGate } from "./components/StartGate";
import { AuthProvider, useAuth } from "./context/AuthContext";
import { PlayerProvider } from "./context/PlayerContext";
import { ThemeProvider } from "./context/ThemeContext";
import { ToastProvider } from "./context/ToastContext";
import { usePageTranslation } from "./i18n/usePageTranslation";

// Code-split pages for performance budget (M3.11)
const Home = lazy(() => import("./pages/Home"));
const Connect = lazy(() => import("./pages/Connect"));
const Remote = lazy(() => import("./pages/Remote"));
const Together = lazy(() => import("./pages/Together"));
const Karaoke = lazy(() => import("./pages/Karaoke"));
const KaraokeJoin = lazy(() => import("./pages/KaraokeJoin"));
const Reader = lazy(() => import("./pages/Reader"));
const Matchmaker = lazy(() => import("./pages/Matchmaker"));
const Discover = lazy(() => import("./pages/Discover"));
const ItemDetail = lazy(() => import("./pages/ItemDetail"));
const Libraries = lazy(() => import("./pages/Libraries"));
const LibraryDetail = lazy(() => import("./pages/LibraryDetail"));
const Search = lazy(() => import("./pages/Search"));
const Collections = lazy(() => import("./pages/Collections"));
const Spotify = lazy(() => import("./pages/Spotify"));
const Requests = lazy(() => import("./pages/Requests"));
const Statistics = lazy(() => import("./pages/Statistics"));
const Account = lazy(() => import("./pages/Account"));
const Photos = lazy(() => import("./pages/Photos"));
const Profiles = lazy(() => import("./pages/Profiles"));
const Invite = lazy(() => import("./pages/Invite"));
const PasswordReset = lazy(() => import("./pages/PasswordReset"));
const MustChangePassword = lazy(() => import("./pages/MustChangePassword"));
const MovieNightGuest = lazy(() => import("./pages/MovieNightGuest"));
const KaraokeSing = lazy(() => import("./pages/KaraokeSing"));
const FriendJoin = lazy(() =>
  import("./pages/FriendPages").then((m) => ({ default: m.FriendJoin })),
);
const SsoDone = lazy(() => import("./pages/SsoDone"));
const FriendSignIn = lazy(() =>
  import("./pages/FriendPages").then((m) => ({ default: m.FriendSignIn })),
);
const Login = lazy(() => import("./pages/Login"));
const Setup = lazy(() => import("./pages/Setup"));
const Users = lazy(() => import("./pages/admin/Users"));
const Ai = lazy(() => import("./pages/admin/Ai"));
const HardwareAdmin = lazy(() => import("./pages/admin/HardwareAdmin"));
const Network = lazy(() => import("./pages/admin/Network"));
const Overview = lazy(() => import("./pages/admin/Overview"));
const LiveTvAdmin = lazy(() => import("./pages/admin/LiveTvAdmin"));
const Settings = lazy(() => import("./pages/admin/Settings"));
const Logs = lazy(() => import("./pages/admin/Logs"));
const Plugins = lazy(() => import("./pages/admin/Plugins"));
const LiveTv = lazy(() => import("./pages/LiveTv"));
const Cameras = lazy(() => import("./pages/Cameras"));
const WebTv = lazy(() => import("./pages/WebTv"));
const TvShell = lazy(() => import("./tv/TvShell"));
const TvHome = lazy(() => import("./tv/TvHome"));
const TvLibrary = lazy(() => import("./tv/TvLibrary"));
const TvItem = lazy(() => import("./tv/TvItem"));
const TvSearch = lazy(() => import("./tv/TvSearch"));
const TvKaraoke = lazy(() => import("./tv/TvKaraoke"));
const TvCameras = lazy(() => import("./tv/TvCameras"));
const TvWebTv = lazy(() => import("./tv/TvWebTv"));
const TvSettings = lazy(() => import("./tv/TvSettings"));

/** A page outside the ordinary layout, in the chosen language like those inside it. */
function translated(Page: Component): Component {
  return () => {
    usePageTranslation();
    return <Page />;
  };
}

const TranslatedMustChange = translated(MustChangePassword);

/** After an administrator set a temporary password, ask for a new one before anything else. */
function MustChangeGate(props: { children: JSX.Element }) {
  const { user } = useAuth();
  return (
    <Show when={user()?.mustChangePassword} fallback={props.children}>
      <TranslatedMustChange />
    </Show>
  );
}

export function App() {
  return (
    <ThemeProvider>
      <ToastProvider>
        <AuthProvider>
          <PlayerProvider>
            <Router>
              <Route path="/invite/:code" component={translated(Invite)} />
              <Route path="/reset/:code" component={translated(PasswordReset)} />
              <Route path="/movie-night/:code" component={translated(MovieNightGuest)} />
              <Route path="/sing/:code?" component={translated(KaraokeSing)} />
              <Route path="/friends/join" component={translated(FriendJoin)} />
              <Route path="/friend-sign-in" component={translated(FriendSignIn)} />
              <Route path="/sso" component={translated(SsoDone)} />
              <Route path="/login" component={translated(Login)} />
              <Route path="/setup" component={translated(Setup)} />
              <Route
                path="/tv"
                component={(props: RouteSectionProps) => (
                  <AuthGuard>
                    <MustChangeGate>
                      <StartGate tv>
                        <TvShell>{props.children}</TvShell>
                      </StartGate>
                    </MustChangeGate>
                  </AuthGuard>
                )}
              >
                <Route path="/" component={TvHome} />
                <Route path="/library/:id" component={TvLibrary} />
                <Route path="/item/:id" component={TvItem} />
                <Route path="/karaoke" component={TvKaraoke} />
                <Route path="/webtv" component={TvWebTv} />
                <Route path="/cameras" component={TvCameras} />
                <Route path="/search" component={TvSearch} />
                <Route path="/settings" component={TvSettings} />
              </Route>
              <Route
                path="/"
                component={(props: RouteSectionProps) => (
                  <AuthGuard>
                    <MustChangeGate>
                      <StartGate>
                        <Layout>{props.children}</Layout>
                      </StartGate>
                    </MustChangeGate>
                  </AuthGuard>
                )}
              >
                <Route path="/" component={Home} />
                <Route path="/libraries" component={Libraries} />
                <Route path="/library/:id" component={LibraryDetail} />
                <Route path="/photos/:id" component={Photos} />
                <Route path="/item/:id" component={ItemDetail} />
                <Route path="/search" component={Search} />
                <Route path="/livetv" component={LiveTv} />
                <Route path="/webtv" component={WebTv} />
                <Route path="/cameras" component={Cameras} />
                <Route path="/collections" component={Collections} />
                <Route path="/spotify" component={Spotify} />
                <Route path="/account" component={Account} />
                <Route path="/connect" component={Connect} />
                <Route path="/remote" component={Remote} />
                <Route path="/together" component={Together} />
                <Route path="/karaoke" component={Karaoke} />
                <Route path="/karaoke/:code" component={KaraokeJoin} />
                <Route path="/read/:id" component={Reader} />
                <Route path="/matchmaker" component={Matchmaker} />
                <Route path="/matchmaker/:id" component={Matchmaker} />
                <Route path="/discover" component={Discover} />
                <Route path="/requests" component={Requests} />
                <Route path="/stats" component={Statistics} />
                <Route path="/profiles" component={Profiles} />
                <Route
                  path="/admin/network"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Network />
                    </AuthGuard>
                  )}
                />
                <Route path="/admin/remote" component={() => <Navigate href="/admin/network" />} />
                <Route
                  path="/admin/users"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Users />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin/ai"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Ai />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin/ai-agents"
                  component={() => <Navigate href="/admin/ai?section=agents" />}
                />
                <Route
                  path="/admin/hardware"
                  component={() => (
                    <AuthGuard adminOnly>
                      <HardwareAdmin />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin/workers"
                  component={() => <Navigate href="/admin/hardware?section=workers" />}
                />
                <Route
                  path="/admin/livetv"
                  component={() => (
                    <AuthGuard adminOnly>
                      <LiveTvAdmin />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Overview />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin/settings"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Settings />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin/plugins"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Plugins />
                    </AuthGuard>
                  )}
                />
                <Route
                  path="/admin/logs"
                  component={() => (
                    <AuthGuard adminOnly>
                      <Logs />
                    </AuthGuard>
                  )}
                />
              </Route>
            </Router>
          </PlayerProvider>
        </AuthProvider>
      </ToastProvider>
    </ThemeProvider>
  );
}

export default App;
