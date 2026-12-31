#![allow(unused_imports)]
//! Transom's private Wayland protocols: `transom_shell_v1`, between the
//! compositor and the desktop shell (protocols/transom-shell-v1.xml), and
//! `transom_capture_v1` / `transom_sharing_v1`, the screen-capture grants
//! and the sharing indicator (protocols/transom-capture-v1.xml,
//! docs/screen-sharing.md).

#![allow(non_upper_case_globals, non_camel_case_types, clippy::all, missing_docs)]

#[cfg(feature = "server")]
pub mod server {
    use wayland_server;
    use wayland_server::protocol::*;
    pub mod __interfaces {
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/transom-shell-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_server_code!("protocols/transom-shell-v1.xml");

    /// transom_capture_v1, transom_capture_pick_v1 and transom_sharing_v1.
    pub mod capture {
        use wayland_protocols::ext::image_capture_source::v1::server::*;
        use wayland_server;
        use wayland_server::protocol::*;
        pub mod __interfaces {
            use wayland_protocols::ext::image_capture_source::v1::server::__interfaces::*;
            use wayland_server::protocol::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocols/transom-capture-v1.xml");
        }
        use self::__interfaces::*;
        wayland_scanner::generate_server_code!("protocols/transom-capture-v1.xml");
    }
}

#[cfg(feature = "client")]
pub mod client {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/transom-shell-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/transom-shell-v1.xml");

    /// transom_capture_v1, transom_capture_pick_v1 and transom_sharing_v1.
    pub mod capture {
        use wayland_client;
        use wayland_client::protocol::*;
        use wayland_protocols::ext::image_capture_source::v1::client::*;
        pub mod __interfaces {
            use wayland_client::protocol::__interfaces::*;
            use wayland_protocols::ext::image_capture_source::v1::client::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocols/transom-capture-v1.xml");
        }
        use self::__interfaces::*;
        wayland_scanner::generate_client_code!("protocols/transom-capture-v1.xml");
    }
}
