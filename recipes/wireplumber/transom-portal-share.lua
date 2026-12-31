-- Transom (docs/screen-sharing.md, Sandboxes): the PipeWire connections
-- xdg-desktop-portal makes for an app's screen share.
--
-- For a share the portal connects on the app's behalf, grants the core,
-- the node factory and the shared stream's node, sets the default to
-- none, and hands the connection to the app. PipeWire marks it "portal",
-- and WirePlumber 0.5.18's own portal rule (find-portal-access.lua, which
-- only looks after cameras) set the default back to everything: any app
-- sharing the screen, a Flatpak app included, could list and record every
-- node (seen in the VM, 2026-12-04). A fixed default of none instead raced
-- with the portal: when it came first, the portal (a client lowering only
-- its own connection's permissions) could no longer grant the stream's
-- node, and the app got a share that ended at once.
--
-- So this permission manager decides it all itself, for those connections:
-- the default none; the core and the node factory (what the portal
-- grants); and a share's node (transom-portal's, named transom-screencast)
-- only when it was made for the same app: its "transom.share.app-id"
-- equals the connection's pipewire.access.portal.app_id. Programs that
-- aren't Flatpak apps all have the app id "" (they can open PipeWire's own
-- socket anyway).
--
-- The Camera portal's connections (media_roles with Camera) get the same
-- treatment from a second permission manager: WirePlumber's rule decides
-- only the cameras' nodes and gives everything else to the app (seen in
-- the VM, R12 phase 2: an app allowed the camera listed 9 nodes, the
-- speakers and another app's screen share among them). Here: the default
-- none; the core and the node factory; the cameras (Video/Source nodes
-- with the role Camera, as WirePlumber's V4L2 and libcamera monitors make
-- them) when the permission store says the app may use the camera, as
-- WirePlumber's rule decides it (always for a program that isn't a
-- Flatpak app, which xdg-desktop-portal doesn't ask about).

log = Log.open_topic ("s-client")

share_pm = PermissionManager ()
share_pm:set_default_permissions (Perm.NONE)
share_pm:set_core_permissions (Perm.RWX)

share_pm:add_interest_match_simple (Perm.R,
  Interest {
    type = "factory",
    Constraint { "factory.name", "=", "client-node" },
  }
)

share_pm:add_interest_match (
  function (_, client, object)
    local mine = client.properties ["pipewire.access.portal.app_id"] or ""
    local its = object.properties ["transom.share.app-id"]
    if its ~= nil and its == mine then
      return Perm.RWX
    end
    return Perm.NONE
  end,
  Interest {
    type = "node",
    Constraint { "node.name", "=", "transom-screencast" },
  }
)

pps = Plugin.find ("portal-permissionstore")

-- Whether the permission store lets an app use the camera ("yes" under
-- devices/camera for its id), as WirePlumber's find-portal-access.lua reads it.
function camera_allowed (app_id)
  if app_id == "" then
    return true
  end
  if pps == nil then
    return false
  end
  local perms = pps:call ("lookup", "devices", "camera")
  if perms then
    for key, values in pairs (perms) do
      if key == app_id then
        for _, v in pairs (values) do
          if v == "yes" then
            return true
          end
        end
      end
    end
  end
  return false
end

camera_pm = PermissionManager ()
camera_pm:set_default_permissions (Perm.NONE)
camera_pm:set_core_permissions (Perm.RWX)

camera_pm:add_interest_match_simple (Perm.R,
  Interest {
    type = "factory",
    Constraint { "factory.name", "=", "client-node" },
  }
)

camera_pm:add_interest_match (
  function (_, client, _)
    local app_id = client.properties ["pipewire.access.portal.app_id"] or ""
    local yes = camera_allowed (app_id)
    log:info (client, "camera portal connection for '" .. app_id .. "': cameras " .. (yes and "allowed" or "not allowed"))
    return yes and Perm.ALL or Perm.NONE
  end,
  Interest {
    type = "node",
    Constraint { "media.role", "=", "Camera" },
    Constraint { "media.class", "=", "Video/Source" },
  }
)

-- PipeWire holds a portal connection back ("gated": no read access to the
-- core) when the app takes it over, until its session manager lets it go,
-- as WirePlumber's own portal rule does.
camera_pm:connect ("client-properties-changed", function (pm, c)
  if c:get_property ("pipewire.access.portal.gated") == "true" then
    c:update_permissions { [0] = "all" }
  end
end)

-- The person allowed or refused the camera since: the permissions follow.
if pps ~= nil then
  pps:connect ("changed", function (p, table, id, deleted, permissions)
    if table == "devices" or id == "camera" then
      camera_pm:update_permissions ()
    end
  end)
end

SimpleEventHook {
  name = "client/transom-find-portal-share-access",
  after = "client/find-config-access",
  before = { "client/find-portal-access", "client/find-default-access" },
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-access" },
    },
  },
  execute = function (event)
    if event:get_data ("permission-manager") ~= nil then
      return
    end
    local client = event:get_subject ()
    local roles = client:get_property ("pipewire.access.portal.media_roles") or ""
    if client:get_property ("pipewire.access") ~= "portal" then
      return
    end
    -- The portal itself keeps everything (as in WirePlumber's rule).
    if client:get_property ("pipewire.access.portal.is_portal") == "yes" then
      return
    end
    if roles:find ("Camera") then
      log:info (client, "Found transom-portal-share's camera PM for a camera portal connection")
      event:set_data ("permission-manager", camera_pm)
    else
      log:info (client, "Found transom-portal-share PM for a screen share's connection")
      event:set_data ("permission-manager", share_pm)
    end
  end
}:register ()

share_pm:activate (Features.ALL, function (_, e)
  if e then
    log:warning ("failed to activate the transom-portal-share permission manager: " .. tostring (e))
  end
end)

camera_pm:activate (Features.ALL, function (_, e)
  if e then
    log:warning ("failed to activate transom-portal-share's camera permission manager: " .. tostring (e))
  end
end)
