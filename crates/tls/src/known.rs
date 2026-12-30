//! What is remembered of servers, so that the next call to one of them is a short greeting: whoever holds the ticket of a connection whose
//! certificate was good needs no certificate again. Only here in memory, and forgotten when the helper is loaded anew.

use alloc::{collections::VecDeque, vec::Vec};
use rustls::NamedGroup;
use rustls::client::{ClientSessionStore, Tls12ClientSessionValue, Tls13ClientSessionValue};
use rustls::pki_types::ServerName;

use crate::lock::Lock;

const MOST_SERVERS: usize = 16;
/// Each is good for one connection.
const MOST_TICKETS: usize = 4;

struct Server {
    name: ServerName<'static>,
    /// The curve that it likes.
    group: Option<NamedGroup>,
    /// TLS 1.2
    session: Option<Tls12ClientSessionValue>,
    tickets: Vec<Tls13ClientSessionValue>,
}

/// The one used last is the last one.
#[derive(Debug)]
pub struct Known(Lock<VecDeque<Server>>);

impl Default for Known {
    fn default() -> Self {
        Self(Lock::new(VecDeque::new()))
    }
}

impl Known {
    fn change(&self, name: ServerName<'static>, change: impl FnOnce(&mut Server)) {
        self.0.with(|all| {
            let mut server = match all.iter().position(|s| s.name == name).and_then(|i| all.remove(i)) {
                Some(server) => server,
                None => Server { name, group: None, session: None, tickets: Vec::new() },
            };
            change(&mut server);
            if all.len() == MOST_SERVERS {
                all.pop_front();
            }
            all.push_back(server);
        });
    }

    fn find<T>(&self, name: &ServerName, get: impl FnOnce(&mut Server) -> Option<T>) -> Option<T> {
        self.0.with(|all| all.iter_mut().find(|s| s.name == *name).and_then(get))
    }
}

impl ClientSessionStore for Known {
    fn set_kx_hint(&self, name: ServerName<'static>, group: NamedGroup) {
        self.change(name, |s| s.group = Some(group));
    }

    fn kx_hint(&self, name: &ServerName<'_>) -> Option<NamedGroup> {
        self.find(name, |s| s.group)
    }

    fn set_tls12_session(&self, name: ServerName<'static>, value: Tls12ClientSessionValue) {
        self.change(name, |s| s.session = Some(value));
    }

    fn tls12_session(&self, name: &ServerName<'_>) -> Option<Tls12ClientSessionValue> {
        self.find(name, |s| s.session.clone())
    }

    fn remove_tls12_session(&self, name: &ServerName<'static>) {
        self.find(name, |s| s.session.take());
    }

    fn insert_tls13_ticket(&self, name: ServerName<'static>, value: Tls13ClientSessionValue) {
        self.change(name, |s| {
            if s.tickets.len() == MOST_TICKETS {
                s.tickets.remove(0);
            }
            s.tickets.push(value);
        });
    }

    fn take_tls13_ticket(&self, name: &ServerName<'static>) -> Option<Tls13ClientSessionValue> {
        self.find(name, |s| s.tickets.pop())
    }
}
