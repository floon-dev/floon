//! How much one address may send, or guess: made-up numbers should not be
//! easy, nor should the password. The addresses are in memory for an hour at most: they are forgotten on the
//! hour, whether or not another report comes.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::Duration,
};

/// An office behind one address has many who open floon at nine.
const MOST: u32 = 60;
const WITHIN: Duration = Duration::from_secs(60 * 60);

/// More addresses than that within the time are not told apart any more.
const ADDRESSES: usize = 100_000;

#[derive(Debug, Default)]
pub struct Limits(Mutex<HashMap<IpAddr, u32>>);

impl Limits {
    /// Counts one from `address`; false when it had too many.
    pub fn take(&self, address: IpAddr) -> bool {
        let mut reports = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let address = whole(address);
        if reports.len() >= ADDRESSES && !reports.contains_key(&address) {
            return false;
        }
        let sent = reports.entry(address).or_default();
        *sent += 1;
        *sent <= MOST
    }

    /// Whether `address` may have another.
    pub fn has_left(&self, address: IpAddr) -> bool {
        let sent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sent.get(&whole(address)).is_none_or(|sent| *sent < MOST)
    }

    /// Forgets all addresses, and how much they sent, every hour.
    pub async fn forget_hourly(&self) {
        loop {
            tokio::time::sleep(WITHIN).await;
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = HashMap::new();
        }
    }
}

/// An IPv6 address as its /64, which one user is given whole.
fn whole(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
        },
        v4 @ IpAddr::V4(_) => v4,
    }
}

#[test]
fn an_address_may_send_so_many() {
    let limits = Limits::default();
    let (one, same) = ("2001:db8::1".parse().unwrap(), "2001:db8::2".parse().unwrap());
    assert!((0..MOST).all(|_| limits.take(one)));
    assert!(!limits.take(same));
    assert!(limits.take("192.0.2.1".parse().unwrap()));
}

#[tokio::test(start_paused = true)]
async fn addresses_are_forgotten_without_another_report() {
    let limits = Limits::default();
    limits.take("192.0.2.1".parse().unwrap());
    let second = Duration::from_secs(1);
    let _ = tokio::time::timeout(WITHIN.saturating_sub(second), limits.forget_hourly()).await;
    assert_eq!(limits.0.lock().unwrap().len(), 1);
    let _ = tokio::time::timeout(WITHIN + second, limits.forget_hourly()).await;
    assert!(limits.0.lock().unwrap().is_empty());
}
