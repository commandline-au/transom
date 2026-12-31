-- Transom (docs/screen-sharing.md, Sandboxes; docs/flatpak.md): WirePlumber
-- links a stream to the node it names (target.object, node.target) whatever
-- the stream's own client may see. A Flatpak app given PipeWire's socket
-- has every video object hidden from it (50-transom-flatpak.conf), yet
-- could still ask for a webcam or another app's screen share by its serial
-- and be linked to it. This hook drops such a target for clients whose
-- access is "flatpak", "bottle" or "restricted": the stream then isn't
-- linked to the video node. Connections the portals make ("portal", what
-- a screen-sharing app is handed) and everyone else's are left alone.

lutils = require ("linking-utils")
log = Log.open_topic ("s-linking")

clients_om = ObjectManager {
  Interest { type = "client" },
}
clients_om:activate ()

local refused = { flatpak = true, bottle = true, restricted = true }

local function client_access (props)
  local id = tonumber (props ["client.id"])
  if id == nil then
    return nil
  end
  local c = clients_om:lookup {
    Constraint { "bound-id", "=", id, type = "gobject" },
  }
  if c == nil then
    return nil
  end
  return c.properties ["pipewire.access.effective"] or c.properties ["pipewire.access"]
end

SimpleEventHook {
  name = "linking/transom-refuse-hidden-target",
  after = { "linking/find-defined-target", "linking/find-audio-group-target",
            "linking/find-filter-target", "linking/find-media-role-target",
            "linking/find-default-target", "linking/find-best-target",
            "linking/get-filter-from-target" },
  before = "linking/prepare-link",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-target" },
    },
  },
  execute = function (event)
    local _, _, si, si_props, _, target = lutils:unwrap_select_target_event (event)
    if not target then
      return
    end
    local class = target.properties ["media.class"] or ""
    if not class:find ("^Video/") then
      return
    end
    local access = client_access (si_props)
    if access and refused [access] then
      log:notice (si, string.format (
          "transom: not linking a stream of a %s client to %s (%s): hidden from it",
          access, tostring (target.properties ["node.name"]), class))
      event:set_data ("target", nil)
    end
  end
}:register ()
