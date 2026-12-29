#[cfg(test)]
pub(crate) mod tests;

use crate::Error;
use std::{ffi::CString, net::IpAddr, num::NonZeroU32, str::FromStr};

#[derive(Debug, Clone)]
pub struct BindDevice {
    index: NonZeroU32,
    name: CString,
    primary_ip: Option<IpAddr>,
}

impl BindDevice {
    #[cfg(not(windows))]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        let c_name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;

        let index = unsafe { libc::if_nametoindex(c_name.as_ptr()) };
        let index = NonZeroU32::new(index)
            .ok_or_else(|| Error::BindDeviceInvalidError(std::io::Error::last_os_error()))?;
        Ok(Self {
            index,
            name: c_name,
            primary_ip: lookup_primary_ip(name),
        })
    }

    #[cfg(windows)]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        // Windows names interfaces by their friendly alias ("Ethernet",
        // "Wi-Fi"). The IP helper API takes that alias directly, so use it
        // instead of a C string.
        let (index, primary_ip) = windows_lookup_interface(name)?;
        let name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;
        Ok(Self {
            index,
            name,
            primary_ip,
        })
    }

    pub fn index(&self) -> NonZeroU32 {
        self.index
    }

    pub fn name(&self) -> &str {
        // We constructed from a string so this can't fail
        unsafe { std::str::from_utf8_unchecked(self.name.to_bytes()) }
    }

    /// First non-loopback address assigned to this interface, if any.
    ///
    /// HTTP clients that cannot use an OS interface selector (notably reqwest
    /// on Windows) bind their outgoing sockets to this source address.
    pub fn primary_ip(&self) -> Option<IpAddr> {
        self.primary_ip
    }

    #[cfg(target_os = "macos")]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        if is_v6 {
            sref.bind_device_by_index_v6(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        } else {
            sref.bind_device_by_index_v4(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub fn bind_sref(&self, sref: &socket2::Socket, _is_v6: bool) -> crate::Result<()> {
        let name = self.name.as_bytes_with_nul();
        sref.bind_device(Some(name))
            .map_err(Error::BindDeviceSetDeviceError)
    }

    #[cfg(windows)]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        windows_bind_sref(sref, self.index, is_v6)
    }
}

impl FromStr for BindDevice {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new_from_name(s)
    }
}

/// Returns whether the named interface is operationally up right now.
///
/// Unknown interfaces and API errors return `Err`; callers implementing a
/// kill switch must treat any error as not up.
pub fn interface_operational(name: &str) -> crate::Result<bool> {
    #[cfg(windows)]
    {
        windows_interface_operational(name)
    }
    #[cfg(not(windows))]
    {
        unix_interface_operational(name)
    }
}

#[cfg(not(windows))]
fn lookup_primary_ip(name: &str) -> Option<IpAddr> {
    use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};

    let interfaces = NetworkInterface::show().ok()?;
    let iface = interfaces.into_iter().find(|iface| iface.name == name)?;
    let mut fallback = None;
    for addr in iface.addr {
        let ip = match addr {
            Addr::V4(v4) => IpAddr::V4(v4.ip),
            Addr::V6(v6) => IpAddr::V6(v6.ip),
        };
        if !ip.is_loopback() && !ip.is_unspecified() {
            if fallback.is_none() {
                fallback = Some(ip);
            }
            if ip.is_ipv4() {
                return Some(ip);
            }
        }
    }
    fallback
}

#[cfg(windows)]
fn windows_lookup_interface(name: &str) -> crate::Result<(NonZeroU32, Option<IpAddr>)> {
    use network_interface::{NetworkInterface, NetworkInterfaceConfig};

    let interfaces = NetworkInterface::show().map_err(|_| Error::BindDeviceInvalid)?;
    let iface = interfaces
        .into_iter()
        .find(|iface| iface.name.eq_ignore_ascii_case(name) || iface.name == name)
        .ok_or(Error::BindDeviceInvalid)?;
    let index = NonZeroU32::new(iface.index).ok_or(Error::BindDeviceInvalid)?;
    let mut fallback = None;
    for addr in iface.addr {
        let ip = match addr {
            network_interface::Addr::V4(v4) => IpAddr::V4(v4.ip),
            network_interface::Addr::V6(v6) => IpAddr::V6(v6.ip),
        };
        if !ip.is_loopback() && !ip.is_unspecified() {
            if fallback.is_none() {
                fallback = Some(ip);
            }
            if ip.is_ipv4() {
                return Ok((index, Some(ip)));
            }
        }
    }
    Ok((index, fallback))
}

#[cfg(windows)]
fn windows_bind_sref(sref: &socket2::Socket, index: NonZeroU32, is_v6: bool) -> crate::Result<()> {
    use std::os::windows::io::AsRawSocket;

    const IPPROTO_IP: i32 = 0;
    const IP_UNICAST_IF: i32 = 31;
    const IPPROTO_IPV6: i32 = 41;
    const IPV6_UNICAST_IF: i32 = 31;
    const SOCKET_ERROR: i32 = -1;

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(
            socket: usize,
            level: i32,
            option_name: i32,
            option_value: *const u8,
            option_length: i32,
        ) -> i32;
    }

    let raw = usize::try_from(sref.as_raw_socket()).map_err(|_| Error::BindDeviceInvalid)?;
    let set = |level: i32, option: i32, value: u32| -> std::io::Result<()> {
        let length = i32::try_from(std::mem::size_of::<u32>())
            .map_err(|_| std::io::Error::other("option size"))?;
        // SAFETY: `value` is a live, aligned u32 and the socket handle is
        // owned by `sref` for the duration of the call.
        let rc = unsafe {
            setsockopt(
                raw,
                level,
                option,
                std::ptr::addr_of!(value).cast::<u8>(),
                length,
            )
        };
        if rc == SOCKET_ERROR {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    };

    // IP_UNICAST_IF expects the interface index in network byte order;
    // IPV6_UNICAST_IF expects it in host byte order. Dual-stack IPv6 sockets
    // can send IPv4-mapped datagrams, so try both options and accept the first
    // one that the socket family supports.
    let v4 = set(IPPROTO_IP, IP_UNICAST_IF, index.get().swap_bytes());
    let v6 = set(IPPROTO_IPV6, IPV6_UNICAST_IF, index.get());
    let result = if is_v6 { v6.or(v4) } else { v4.or(v6) };
    result.map_err(Error::BindDeviceSetDeviceError)
}

#[cfg(windows)]
fn windows_interface_operational(name: &str) -> crate::Result<bool> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

    const AF_UNSPEC: u32 = 0;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const MAX_ATTEMPTS: usize = 4;

    let mut size: u32 = 15_000;
    for _ in 0..MAX_ATTEMPTS {
        // u64 elements guarantee the alignment required by the adapter struct.
        let words = (size as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buffer = vec![0u64; words.max(1)];
        // SAFETY: GetAdaptersAddresses writes at most `size` bytes into the
        // aligned buffer and updates `size` if the buffer is too small.
        let result = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC,
                GET_ADAPTERS_ADDRESSES_FLAGS(0),
                None,
                Some(buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            )
        };
        if result == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if result != ERROR_SUCCESS {
            return Err(Error::BindDeviceInvalid);
        }
        let mut current = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the linked list lives inside `buffer` until the next loop
        // iteration and each node is valid for the duration of the traversal.
        unsafe {
            while !current.is_null() {
                let adapter = &*current;
                let friendly = adapter.FriendlyName.to_string();
                if let Ok(friendly) = friendly
                    && (friendly.eq_ignore_ascii_case(name) || friendly == name)
                {
                    return Ok(adapter.OperStatus == IfOperStatusUp);
                }
                current = adapter.Next;
            }
        }
        return Err(Error::BindDeviceInvalid);
    }
    Err(Error::BindDeviceInvalid)
}

#[cfg(not(windows))]
fn unix_interface_operational(name: &str) -> crate::Result<bool> {
    let c_name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;
    let mut interfaces: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs initializes the pointer; it is freed below.
    if unsafe { libc::getifaddrs(&mut interfaces) } != 0 {
        return Err(Error::BindDeviceInvalid);
    }
    let mut found = false;
    let mut up = false;
    let mut current = interfaces;
    // SAFETY: `current` walks the linked list allocated by getifaddrs.
    unsafe {
        while !current.is_null() {
            let ifa = &*current;
            if !ifa.ifa_name.is_null()
                && libc::strcmp(ifa.ifa_name, c_name.as_ptr()) == 0
            {
                found = true;
                let flags = ifa.ifa_flags;
                if (flags & libc::IFF_UP as u32) != 0 && (flags & libc::IFF_RUNNING as u32) != 0 {
                    up = true;
                    break;
                }
            }
            current = ifa.ifa_next;
        }
        libc::freeifaddrs(interfaces);
    }
    if found {
        Ok(up)
    } else {
        Err(Error::BindDeviceInvalid)
    }
}