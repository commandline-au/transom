// Copyright © SixtyFPS GmbH <info@slint.dev> (Slint's winit backend,
// accesskit.rs, 1.18.1, which this follows closely); Transom's changes.
// SPDX-License-Identifier: GPL-3.0-only

//! Transom's Slint windows on the accessibility bus (R14;
//! docs/accessibility.md): each window's elements as an AccessKit tree,
//! which AccessKit's Linux adapter offers screen readers (Orca) over
//! AT-SPI. The tree is built from Slint's own accessibility properties,
//! as Slint's winit backend does it (Transom's windows use a platform of
//! their own, transom-ui's Wayland one and the compositor's, so Slint's
//! adapter isn't there); the code is that backend's, made to work through
//! the small `Host` trait any window can provide.
//!
//! The whole element tree is one AccessKit tree. A change to an element's
//! properties sends just that node again; a change to the tree's shape
//! (an element added or taken away) sends the whole tree again, with the
//! same node ids, so screen readers see nodes change rather than a new
//! tree. Nothing is built until a screen reader asks: AccessKit's adapter
//! stays idle while the accessibility bus says no assistive technology is
//! in use.

use std::cell::RefCell;
use std::collections::HashMap;
use std::pin::Pin;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use accesskit::{Action, ActionRequest, Live, Node, NodeId, Orientation, Role, Toggled, Tree, TreeId, TreeUpdate};
use i_slint_core::accessibility::{find_exposed_text_input, nearest_accessible_item, AccessibilityAction, AccessibleStringProperty, SupportedAccessibilityAction};
use i_slint_core::input::FocusReason;
use i_slint_core::item_tree::{ItemTreeRc, ItemTreeRef, ItemTreeWeak};
use i_slint_core::items::{ItemRc, WindowItem};
use i_slint_core::lengths::{LogicalPoint, ScaleFactor};
use i_slint_core::properties::PropertyTracker;
use i_slint_core::window::{PopupWindowLocation, WindowInner};
use i_slint_core::SharedString;

/// What a window gives the accessibility tree.
pub trait Host {
    fn window(&self) -> &slint::Window;
    fn renderer(&self) -> &dyn i_slint_core::renderer::Renderer;
    /// The window has the keyboard.
    fn has_focus(&self) -> bool;
    /// Where the window keeps its `Access`.
    fn access(&self) -> &RefCell<Option<Access>>;
}

thread_local! {
    /// The windows with an accessibility tree, by id, for AccessKit's
    /// requests (they come from its own thread).
    static HOSTS: RefCell<HashMap<u64, Weak<dyn Host>>> = RefCell::new(HashMap::new());
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Runs `f` with the host's `Access`, on the UI thread.
fn with_access(win: &Weak<dyn Host>, f: impl FnOnce(&mut Access, &Rc<dyn Host>)) {
    let Some(host) = win.upgrade() else { return };
    let cell = host.access();
    let Ok(mut guard) = cell.try_borrow_mut() else { return };
    if let Some(a) = guard.as_mut() {
        f(a, &host);
    }
}

/// A job for the windows' thread.
pub type Job = Box<dyn FnOnce() + Send>;

static POSTER: std::sync::OnceLock<Box<dyn Fn(Job) + Send + Sync>> = std::sync::OnceLock::new();

/// How work from AccessKit's thread reaches the windows' thread: Slint's
/// event loop unless set (the compositor runs Slint without one, and
/// passes the job to its own loop).
pub fn set_poster(f: impl Fn(Job) + Send + Sync + 'static) {
    let _ = POSTER.set(Box::new(f));
}

/// From AccessKit's thread to the window's.
fn post(id: u64, f: impl FnOnce(&mut Access, &Rc<dyn Host>) + Send + 'static) {
    let job: Job = Box::new(move || {
        let win = HOSTS.with(|h| h.borrow().get(&id).cloned());
        if let Some(win) = win {
            with_access(&win, f);
        }
    });
    match POSTER.get() {
        Some(p) => p(job),
        None => {
            let _ = slint::invoke_from_event_loop(job);
        }
    }
}

struct Activation(u64);
impl accesskit::ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        // Built on the window's thread, then given to the adapter.
        post(self.0, |a, _| a.send_initial_tree());
        None
    }
}

struct Actions(u64);
impl accesskit::ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        post(self.0, move |a, host| {
            if let Some(deferred) = a.handle_request(request) {
                deferred.invoke(host.window());
            }
        });
    }
}

struct Deactivation(u64);
impl accesskit::DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        post(self.0, |a, _| {
            a.initial_tree_sent = false;
            a.nodes.text_state.clear_all();
        });
    }
}

/// One window's accessibility tree.
pub struct Access {
    id: u64,
    inner: accesskit_unix::Adapter,
    win: Weak<dyn Host>,
    nodes: NodeCollection,
    global_property_tracker: Pin<Box<AccessibilityPropertyTracker>>,
    pending_update: bool,
    initial_tree_sent: bool,
}

impl Drop for Access {
    fn drop(&mut self) {
        let id = self.id;
        HOSTS.with(|h| h.borrow_mut().remove(&id));
    }
}

impl Access {
    /// Starts the window's tree (built when a screen reader asks for it).
    pub fn new(host: &Rc<dyn Host>) -> Access {
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let win = Rc::downgrade(host);
        HOSTS.with(|h| h.borrow_mut().insert(id, win.clone()));
        Access {
            id,
            inner: accesskit_unix::Adapter::new(Activation(id), Actions(id), Deactivation(id)),
            win: win.clone(),
            nodes: NodeCollection {
                next_component_id: 1,
                free_component_ids: Default::default(),
                root_node_id: NodeId(0),
                components_by_id: Default::default(),
                component_ids: Default::default(),
                all_nodes: Default::default(),
                focused_node_tracker: Box::pin(PropertyTracker::new_with_dirty_handler(DelegateFocusPropertyTracker { win: win.clone() })),
                text_state: Default::default(),
            },
            global_property_tracker: Box::pin(PropertyTracker::new_with_dirty_handler(AccessibilityPropertyDirtyHandler { win })),
            pending_update: false,
            initial_tree_sent: false,
        }
    }

    fn send_initial_tree(&mut self) {
        let win = self.win.clone();
        let tracker = self.global_property_tracker.as_ref();
        let nodes = &mut self.nodes;
        self.inner.update_if_active(|| nodes.build_new_tree(&win, tracker));
        self.initial_tree_sent = true;
    }

    /// The window got or lost the keyboard.
    pub fn focus_changed(&mut self, focused: bool) {
        self.inner.update_window_focus_state(focused);
        self.global_property_tracker.set_dirty();
        self.invoke_later(|a| a.rebuild_tree_of_dirty_nodes());
    }

    /// Slint moved the keyboard focus to another element.
    pub fn handle_focus_item_change(&mut self) {
        // Ignore focus changes until an initial tree was sent, to avoid sending `tree: None`.
        if !self.initial_tree_sent {
            return;
        }
        // Don't send a tree update now with an empty tree/node list when the
        // structure changed: the focus node may not be known yet; the
        // pending update sets it.
        if self.pending_update {
            return;
        }
        let focus = self.nodes.focus_node(&self.win);
        self.inner.update_if_active(|| TreeUpdate { nodes: Vec::new(), tree: None, tree_id: TreeId::ROOT, focus })
    }

    fn handle_request(&self, request: ActionRequest) -> Option<DeferredAction> {
        let a = match request.action {
            Action::Click => AccessibilityAction::Default,
            Action::Focus => {
                return self.nodes.item_rc_for_node_id(request.target_node).map(DeferredAction::SetFocus);
            }
            Action::Decrement => AccessibilityAction::Decrement,
            Action::Increment => AccessibilityAction::Increment,
            Action::ReplaceSelectedText => {
                let Some(accesskit::ActionData::Value(v)) = request.data else { return None };
                AccessibilityAction::ReplaceSelectedText(SharedString::from(&*v))
            }
            Action::SetValue => match request.data {
                Some(accesskit::ActionData::Value(v)) => AccessibilityAction::SetValue(SharedString::from(&*v)),
                Some(accesskit::ActionData::NumericValue(v)) => AccessibilityAction::SetValue(i_slint_core::format!("{v}")),
                _ => return None,
            },
            Action::Expand => AccessibilityAction::Expand,
            Action::SetTextSelection => {
                let Some(accesskit::ActionData::SetTextSelection(sel)) = request.data.as_ref() else {
                    return None;
                };
                // A TextPosition names a TextRun sub-NodeId, so decode it back to the wrapper.
                let (wrapper_parent, _) = decode_sub_node_id(sel.focus.node)?;
                if wrapper_parent != request.target_node {
                    return None;
                }
                let wrapper_item = self.nodes.item_rc_for_node_id(wrapper_parent)?;
                let host = self.win.upgrade()?;
                let (inner_item_rc, text_input) = find_exposed_text_input(&wrapper_item)?;
                let state = self.nodes.text_state.get_or_update_cache_entry_ref(&inner_item_rc, Default::default);
                let (anchor, focus) = state.decode_selection(host.renderer(), text_input.as_pin_ref(), &inner_item_rc, inner_item_rc.geometry().size, &sel.anchor, &sel.focus)?;
                AccessibilityAction::SetSelectionOffsets(anchor as i32, focus as i32)
            }
            _ => return None,
        };
        self.nodes.item_rc_for_node_id(request.target_node).map(|item| DeferredAction::InvokeAccessibleAction(item, a))
    }

    /// The tree's shape changed (an element tree made): sent whole again.
    pub fn reload_tree(&mut self) {
        if self.pending_update {
            return;
        }
        self.pending_update = true;
        self.invoke_later(|a| {
            a.pending_update = false;
            let win = a.win.clone();
            let tracker = a.global_property_tracker.as_ref();
            let nodes = &mut a.nodes;
            a.inner.update_if_active(|| nodes.build_new_tree(&win, tracker))
        });
    }

    /// An element tree went away.
    pub fn unregister_item_tree(&mut self, component: ItemTreeRef) {
        let component_ptr = ItemTreeRef::as_ptr(component);
        if let Some(component_id) = self.nodes.component_ids.remove(&component_ptr) {
            self.nodes.components_by_id.remove(&component_id);
            self.nodes.free_component_ids.push(component_id);
        }
        self.nodes.text_state.component_destroyed(component);
        self.reload_tree();
    }

    fn rebuild_tree_of_dirty_nodes(&mut self) {
        if !self.global_property_tracker.is_dirty() && !self.nodes.focused_node_tracker.is_dirty() {
            return;
        }
        // Triggered by a timer, the node tree may have been emptied meanwhile
        // by a change of shape.
        if self.nodes.all_nodes.is_empty() {
            return;
        }
        // The pending update rebuilds the whole tree anyway.
        if self.pending_update {
            return;
        }
        let Some(host) = self.win.upgrade() else { return };
        let window = host.window();
        let nodes = &mut self.nodes;
        let tracker = self.global_property_tracker.as_ref();
        let win = self.win.clone();
        self.inner.update_if_active(|| {
            tracker.evaluate_as_dependency_root(|| {
                let nodes_vec: Vec<(NodeId, Node)> = nodes
                    .all_nodes
                    .iter()
                    .flat_map(|cached_node| {
                        cached_node
                            .tracker
                            .as_ref()
                            .evaluate_if_dirty(|| {
                                let scale_factor = ScaleFactor::new(window.scale_factor());
                                let Some(item) = nodes.item_rc_for_node_id(cached_node.id) else {
                                    return Vec::new();
                                };
                                let mut node = nodes.build_node_without_children(&item, scale_factor, Default::default());
                                node.set_children(cached_node.children.clone());
                                let mut emitted: Vec<(NodeId, Node)> = Vec::new();
                                nodes.try_emit_text_input_accessibility(&item, &mut node, cached_node.id, scale_factor, Default::default(), &mut emitted, &*host);
                                let mut out = Vec::with_capacity(1 + emitted.len());
                                out.push((cached_node.id, node));
                                out.extend(emitted);
                                out
                            })
                            .unwrap_or_default()
                    })
                    .collect();
                let focus = nodes.focus_node(&win);
                TreeUpdate { nodes: nodes_vec, tree: None, tree_id: TreeId::ROOT, focus }
            })
        })
    }

    fn invoke_later(&self, callback: impl FnOnce(&mut Access) + 'static) {
        let win = self.win.clone();
        i_slint_core::timers::Timer::single_shot(Default::default(), move || {
            with_access(&win, |a, _| callback(a));
        });
    }
}

const NODE_ID_INDEX_BITS: u32 = 16;
const NODE_ID_INDEX_MASK: u64 = (1 << NODE_ID_INDEX_BITS) - 1;
const NODE_ID_COMPONENT_BITS: u32 = 22;
const NODE_ID_COMPONENT_MASK: u64 = (1 << NODE_ID_COMPONENT_BITS) - 1;

// NodeIds for the TextRun children of a text input: bits 38..=63 a
// sub-index (per parent, never 0), bits 0..=37 the parent's NodeId.
const NODE_ID_PARENT_BITS: u32 = NODE_ID_INDEX_BITS + NODE_ID_COMPONENT_BITS;
const NODE_ID_PARENT_MASK: u64 = (1u64 << NODE_ID_PARENT_BITS) - 1;

fn encode_sub_node_id(parent: NodeId, sub_index: u32) -> NodeId {
    NodeId(((sub_index as u64) << NODE_ID_PARENT_BITS) | (parent.0 & NODE_ID_PARENT_MASK))
}

fn decode_sub_node_id(id: NodeId) -> Option<(NodeId, u32)> {
    let sub_index = (id.0 >> NODE_ID_PARENT_BITS) as u32;
    (sub_index != 0).then_some((NodeId(id.0 & NODE_ID_PARENT_MASK), sub_index))
}

fn is_text_input_role(role: Role) -> bool {
    matches!(role, Role::TextInput | Role::MultilineTextInput | Role::PasswordInput | Role::SearchInput | Role::NumberInput)
}

fn wraps_text_input(role: Role) -> bool {
    is_text_input_role(role) || role == Role::SpinButton
}

struct NodeCollection {
    next_component_id: u32,
    free_component_ids: Vec<u32>,
    components_by_id: HashMap<u32, ItemTreeWeak>,
    component_ids: HashMap<NonNull<u8>, u32>,
    all_nodes: Vec<CachedNode>,
    root_node_id: NodeId,
    focused_node_tracker: Pin<Box<PropertyTracker<false, DelegateFocusPropertyTracker>>>,
    /// Emission state, keyed by the inner TextInput's ItemRc; it outlives
    /// the edits it describes, so NodeIds stay stable.
    text_state: i_slint_core::item_rendering::ItemCache<i_slint_core::textlayout::sharedparley::CachedTextInputAccessibilityState>,
}

impl NodeCollection {
    fn focus_node(&mut self, win: &Weak<dyn Host>) -> NodeId {
        win.upgrade()
            .filter(|host| host.has_focus())
            .and_then(|host| {
                let window_inner = WindowInner::from_pub(host.window());
                window_inner
                    .focus_item
                    .borrow()
                    .upgrade()
                    .map(|focus_item| {
                        let parent = nearest_accessible_item(focus_item);
                        self.focused_node_tracker
                            .as_ref()
                            .evaluate(|| parent.accessible_string_property(AccessibleStringProperty::DelegateFocus))
                            .and_then(|s| s.parse::<usize>().ok())
                            .and_then(|i| i_slint_core::accessibility::accessible_descendents(&parent).nth(i))
                            .unwrap_or(parent)
                    })
                    .or_else(|| window_inner.try_component().map(ItemRc::new_root))
                    .map(|focus_item| self.find_node_id_by_item_rc(focus_item))
            })
            .unwrap_or(self.root_node_id)
    }

    fn item_rc_for_node_id(&self, id: NodeId) -> Option<ItemRc> {
        let component_id: u32 = ((id.0 >> NODE_ID_INDEX_BITS) & NODE_ID_COMPONENT_MASK) as _;
        let index: u32 = (id.0 & NODE_ID_INDEX_MASK) as _;
        let component = self.components_by_id.get(&component_id)?.upgrade()?;
        Some(ItemRc::new(component, index))
    }

    fn find_node_id_by_item_rc(&mut self, mut item: ItemRc) -> NodeId {
        item = nearest_accessible_item(item);
        self.encode_item_node_id(&item)
    }

    fn alloc_component_id(&mut self) -> u32 {
        self.free_component_ids.pop().unwrap_or_else(|| {
            let id = self.next_component_id;
            self.next_component_id += 1;
            id
        })
    }

    fn encode_item_node_id(&mut self, item: &ItemRc) -> NodeId {
        let component = item.item_tree();
        let component_ptr = ItemTreeRef::as_ptr(ItemTreeRc::borrow(component));
        let component_id = match self.component_ids.get(&component_ptr) {
            Some(&component_id) => component_id,
            None => {
                let component_id = self.alloc_component_id();
                self.component_ids.insert(component_ptr, component_id);
                self.components_by_id.insert(component_id, ItemTreeRc::downgrade(component));
                component_id
            }
        };
        let index = item.index();
        NodeId((component_id as u64) << NODE_ID_INDEX_BITS | (index as u64 & NODE_ID_INDEX_MASK))
    }

    fn build_node_for_item_recursively(&mut self, item: ItemRc, nodes: &mut Vec<(NodeId, Node)>, popups: &[AccessiblePopup], scale_factor: ScaleFactor, window_position: LogicalPoint, host: &dyn Host) -> NodeId {
        let id = self.encode_item_node_id(&item);
        let popup_children = popups
            .iter()
            .filter_map(|popup| {
                if popup.parent_node != id {
                    return None;
                }
                let popup_item = ItemRc::new_root(popup.component.clone());
                Some(self.build_node_for_item_recursively(popup_item, nodes, popups, scale_factor, popup.location, host))
            })
            .collect::<Vec<_>>();
        let descendant_children = i_slint_core::accessibility::accessible_descendents(&item)
            .map(|child| self.build_node_for_item_recursively(child, nodes, popups, scale_factor, window_position, host))
            .chain(popup_children)
            .collect::<Vec<NodeId>>();
        let tracker = Box::pin(PropertyTracker::default());
        // One tracker for both the wrapper attributes and the text emission.
        let (node, text_run_nodes) = {
            let mut text_run_nodes: Vec<(NodeId, Node)> = Vec::new();
            let node = tracker.as_ref().evaluate(|| {
                let mut n = self.build_node_without_children(&item, scale_factor, window_position);
                n.set_children(descendant_children.clone());
                self.try_emit_text_input_accessibility(&item, &mut n, id, scale_factor, window_position, &mut text_run_nodes, host);
                n
            });
            (node, text_run_nodes)
        };
        // Only the regular descendants: every emit pushes the TextRun children again.
        self.all_nodes.push(CachedNode { id, children: descendant_children, tracker });
        nodes.push((id, node));
        nodes.extend(text_run_nodes);
        id
    }

    /// Emits the TextRun children of a text input, and the value and selection on `wrapper_node`.
    #[allow(clippy::too_many_arguments)]
    fn try_emit_text_input_accessibility(&self, item: &ItemRc, wrapper_node: &mut Node, wrapper_id: NodeId, scale_factor: ScaleFactor, window_position: LogicalPoint, text_run_nodes: &mut Vec<(NodeId, Node)>, host: &dyn Host) {
        if !wraps_text_input(wrapper_node.role()) {
            return;
        }
        let Some((inner_item_rc, text_input)) = find_exposed_text_input(item) else {
            return;
        };
        let mut state = self.text_state.get_or_update_cache_entry_ref(&inner_item_rc, Default::default);
        // The inner TextInput's geometry: a LineEdit insets it for its border.
        let inner_geometry = inner_item_rc.geometry();
        let inner_absolute_origin = inner_item_rc.map_to_window(inner_geometry.origin) + window_position.to_vector();
        let physical_origin = (inner_absolute_origin * scale_factor).cast::<f64>();
        let mut update = TreeUpdate { nodes: Vec::new(), tree: None, tree_id: TreeId::ROOT, focus: NodeId(0) };
        let emitted_runs = state.emit(host.renderer(), text_input.as_pin_ref(), &inner_item_rc, inner_geometry.size, &mut update, wrapper_node, wrapper_id, (physical_origin.x, physical_origin.y), encode_sub_node_id);
        if emitted_runs && item.supported_accessibility_actions().contains(SupportedAccessibilityAction::SetSelectionOffsets) {
            wrapper_node.add_action(Action::SetTextSelection);
        }
        text_run_nodes.extend(update.nodes);
    }

    fn tree_info(&self, root: NodeId) -> Tree {
        let mut tree = Tree::new(root);
        tree.toolkit_name = Some("Slint (Transom)".into());
        tree.toolkit_version = Some("1.18.1".into());
        tree
    }

    fn build_new_tree(&mut self, win: &Weak<dyn Host>, property_tracker: Pin<&AccessibilityPropertyTracker>) -> TreeUpdate {
        let empty = |root| TreeUpdate { nodes: Default::default(), tree: Default::default(), tree_id: TreeId::ROOT, focus: root };
        let Some(host) = win.upgrade() else { return empty(self.root_node_id) };
        let window = host.window();
        let window_inner = WindowInner::from_pub(window);
        window_inner.ensure_tree_instantiated();
        let Some(component) = window_inner.try_component() else { return empty(self.root_node_id) };
        let root_item = ItemRc::new_root(component);
        let popups = window_inner
            .active_popups()
            .iter()
            .filter_map(|popup| {
                let PopupWindowLocation::ChildWindow(location) = popup.location else {
                    return None;
                };
                let parent_item = nearest_accessible_item(popup.parent_item.upgrade()?);
                let parent_node = self.encode_item_node_id(if parent_item.is_accessible() { &parent_item } else { &root_item });
                Some(AccessiblePopup { location, parent_node, component: popup.component.clone() })
            })
            .collect::<Vec<_>>();
        self.all_nodes.clear();
        let mut nodes = Vec::new();
        let root_id = property_tracker.evaluate_as_dependency_root(|| self.build_node_for_item_recursively(root_item, &mut nodes, &popups, ScaleFactor::new(window.scale_factor()), Default::default(), &*host));
        self.root_node_id = root_id;
        let focus = self.focus_node(win);
        TreeUpdate { nodes, tree: Some(self.tree_info(root_id)), tree_id: TreeId::ROOT, focus }
    }

    fn build_node_without_children(&self, item: &ItemRc, scale_factor: ScaleFactor, window_position: LogicalPoint) -> Node {
        use i_slint_core::items::AccessibleRole as R;
        let is_checkable = item.accessible_string_property(AccessibleStringProperty::Checkable).is_some_and(|x| x == "true");
        let (role, label) = if let Some(window_item) = item.downcast::<WindowItem>() {
            (Role::Window, Some(window_item.as_pin_ref().title().to_string()))
        } else {
            (
                match item.accessible_role() {
                    R::None => Role::Unknown,
                    R::Button => Role::Button,
                    R::Checkbox => Role::CheckBox,
                    R::Combobox => Role::ComboBox,
                    R::Groupbox => Role::Group,
                    R::List => Role::ListBox,
                    R::Slider => Role::Slider,
                    R::Spinbox => Role::SpinButton,
                    R::Tab => Role::Tab,
                    R::TabList => Role::TabList,
                    R::TabPanel => Role::TabPanel,
                    R::Text => Role::Label,
                    R::Table => Role::Table,
                    R::Tree => Role::Tree,
                    R::TextInput => {
                        if let Some(text_input) = i_slint_core::accessibility::find_text_input(item) {
                            if !text_input.single_line.get_internal() {
                                Role::MultilineTextInput
                            } else {
                                match text_input.input_type.get_internal() {
                                    i_slint_core::items::InputType::Decimal | i_slint_core::items::InputType::Number => Role::NumberInput,
                                    i_slint_core::items::InputType::Password => Role::PasswordInput,
                                    i_slint_core::items::InputType::Search => Role::SearchInput,
                                    _ => Role::TextInput,
                                }
                            }
                        } else {
                            Role::TextInput
                        }
                    }
                    R::ProgressIndicator => Role::ProgressIndicator,
                    R::Switch => Role::Switch,
                    R::ListItem => Role::ListBoxOption,
                    R::Image => Role::Image,
                    R::RadioButton => Role::RadioButton,
                    R::RadioGroup => Role::RadioGroup,
                    R::WindowTitleBar => Role::TitleBar,
                    R::Banner => Role::Banner,
                    R::Complementary => Role::Complementary,
                    R::ContentInfo => Role::ContentInfo,
                    R::Form => Role::Form,
                    R::Main => Role::Main,
                    R::Navigation => Role::Navigation,
                    R::Region => Role::Region,
                    R::Search => Role::Search,
                    _ => Role::Unknown,
                },
                item.accessible_string_property(AccessibleStringProperty::Label).map(|x| x.to_string()),
            )
        };
        let mut node = Node::new(role);
        if let Some(label) = label {
            if role == Role::Label {
                node.set_value(label);
            } else {
                node.set_label(label);
            }
        }
        if item.accessible_string_property(AccessibleStringProperty::Enabled).is_some_and(|x| x != "true") {
            node.set_disabled();
        }
        if !item.is_visible() {
            node.set_hidden();
        }
        if item.borrow().as_ref().clips_children() {
            node.set_clips_children();
        }
        let geometry = item.geometry();
        let absolute_origin = item.map_to_window(geometry.origin) + window_position.to_vector();
        let physical_origin = (absolute_origin * scale_factor).cast::<f64>();
        let physical_size = (geometry.size * scale_factor).cast::<f64>();
        node.set_bounds(accesskit::Rect { x0: physical_origin.x, y0: physical_origin.y, x1: physical_origin.x + physical_size.width, y1: physical_origin.y + physical_size.height });
        let is_checked = is_checkable && item.accessible_string_property(AccessibleStringProperty::Checked).is_some_and(|x| x == "true");
        if is_checkable {
            node.set_toggled(if is_checked { Toggled::True } else { Toggled::False });
        }
        if let Some(description) = item.accessible_string_property(AccessibleStringProperty::Description) {
            node.set_description(description.to_string());
        }
        if let Some(id) = item.accessible_string_property(AccessibleStringProperty::Id) {
            node.set_author_id(id.to_string());
        }
        if item.accessible_string_property(AccessibleStringProperty::Expandable).is_some_and(|x| x == "true") {
            node.set_expanded(item.accessible_string_property(AccessibleStringProperty::Expanded).is_some_and(|x| x == "true"));
        }
        if matches!(role, Role::Button | Role::CheckBox | Role::ComboBox | Role::ListBoxOption | Role::MultilineTextInput | Role::NumberInput | Role::PasswordInput | Role::SearchInput | Role::Slider | Role::SpinButton | Role::Tab | Role::TextInput) {
            node.add_action(Action::Focus);
        }
        if let Some(min) = item.accessible_string_property(AccessibleStringProperty::ValueMinimum).and_then(|min| min.parse().ok()) {
            node.set_min_numeric_value(min);
        }
        if let Some(max) = item.accessible_string_property(AccessibleStringProperty::ValueMaximum).and_then(|max| max.parse().ok()) {
            node.set_max_numeric_value(max);
        }
        if let Some(step) = item.accessible_string_property(AccessibleStringProperty::ValueStep).and_then(|step| step.parse().ok()) {
            node.set_numeric_value_step(step);
        }
        if let Some(value) = item.accessible_string_property(AccessibleStringProperty::Value) {
            match value.parse() {
                Ok(numeric) if role == Role::SpinButton => {
                    node.set_numeric_value(numeric);
                    node.set_value(value.to_string());
                }
                Ok(numeric) if !is_text_input_role(role) => node.set_numeric_value(numeric),
                _ => node.set_value(value.to_string()),
            }
        }
        if let Some(placeholder) = item.accessible_string_property(AccessibleStringProperty::PlaceholderText) {
            node.set_placeholder(placeholder.to_string());
        }
        if item.accessible_string_property(AccessibleStringProperty::ReadOnly).is_some_and(|x| x == "true") {
            node.set_read_only();
        }
        if let Some(orientation) = item.accessible_string_property(AccessibleStringProperty::Orientation).and_then(|s| s.parse::<i_slint_core::items::Orientation>().ok()) {
            node.set_orientation(match orientation {
                i_slint_core::items::Orientation::Horizontal => Orientation::Horizontal,
                i_slint_core::items::Orientation::Vertical => Orientation::Vertical,
            });
        }
        if let Some(live) = item.accessible_string_property(AccessibleStringProperty::LiveRegion).and_then(|s| s.parse::<i_slint_core::items::AccessibleLiveness>().ok()) {
            node.set_live(match live {
                i_slint_core::items::AccessibleLiveness::Off => Live::Off,
                i_slint_core::items::AccessibleLiveness::Polite => Live::Polite,
                i_slint_core::items::AccessibleLiveness::Assertive => Live::Assertive,
                _ => Live::Off,
            });
        }
        if item.accessible_string_property(AccessibleStringProperty::ItemSelectable).is_some_and(|x| x == "true") {
            node.set_selected(item.accessible_string_property(AccessibleStringProperty::ItemSelected).is_some_and(|x| x == "true"));
        }
        if let Some(position_in_set) = item.accessible_string_property(AccessibleStringProperty::ItemIndex).and_then(|s| s.parse::<usize>().ok()) {
            node.set_position_in_set(position_in_set);
        }
        if let Some(size_of_set) = item.accessible_string_property(AccessibleStringProperty::ItemCount).and_then(|s| s.parse::<usize>().ok()) {
            node.set_size_of_set(size_of_set);
        }
        let supported = item.supported_accessibility_actions();
        if supported.contains(SupportedAccessibilityAction::Default) {
            node.add_action(Action::Click);
        }
        if supported.contains(SupportedAccessibilityAction::Decrement) {
            node.add_action(Action::Decrement);
        }
        if supported.contains(SupportedAccessibilityAction::Increment) {
            node.add_action(Action::Increment);
        }
        if supported.contains(SupportedAccessibilityAction::SetValue) {
            node.add_action(Action::SetValue);
        }
        if supported.contains(SupportedAccessibilityAction::ReplaceSelectedText) {
            node.add_action(Action::ReplaceSelectedText);
        }
        if supported.contains(SupportedAccessibilityAction::Expand) {
            node.add_action(Action::Expand);
        }
        node
    }
}

type AccessibilityPropertyTracker = PropertyTracker<true, AccessibilityPropertyDirtyHandler>;

struct AccessibilityPropertyDirtyHandler {
    win: Weak<dyn Host>,
}

impl i_slint_core::properties::PropertyDirtyHandler for AccessibilityPropertyDirtyHandler {
    fn notify(self: Pin<&Self>) {
        let win = self.win.clone();
        i_slint_core::timers::Timer::single_shot(Default::default(), move || {
            with_access(&win, |a, _| a.rebuild_tree_of_dirty_nodes());
        })
    }
}

struct DelegateFocusPropertyTracker {
    win: Weak<dyn Host>,
}

impl i_slint_core::properties::PropertyDirtyHandler for DelegateFocusPropertyTracker {
    fn notify(self: Pin<&Self>) {
        let win = self.win.clone();
        i_slint_core::timers::Timer::single_shot(Default::default(), move || {
            with_access(&win, |a, _| a.handle_focus_item_change());
        })
    }
}

struct CachedNode {
    id: NodeId,
    children: Vec<NodeId>,
    tracker: Pin<Box<PropertyTracker>>,
}

enum DeferredAction {
    SetFocus(ItemRc),
    InvokeAccessibleAction(ItemRc, AccessibilityAction),
}

impl DeferredAction {
    fn invoke(&self, window: &slint::Window) {
        match self {
            // As a click's focus, for compatibility (as Slint does).
            DeferredAction::SetFocus(item) => WindowInner::from_pub(window).set_focus_item(item, true, FocusReason::PointerClick),
            DeferredAction::InvokeAccessibleAction(item, action) => item.accessible_action(action),
        }
    }
}

struct AccessiblePopup {
    location: LogicalPoint,
    parent_node: NodeId,
    component: ItemTreeRc,
}
