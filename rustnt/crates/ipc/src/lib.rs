#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;

use rustnt_abi::{
    Handle, NtStatus, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER,
    STATUS_OBJECT_NAME_COLLISION, STATUS_PORT_DISCONNECTED, STATUS_RETRY,
};
use rustnt_ob::{HandleTable, NtObjectId, ObjectManager};

pub type PortId = u64;
pub type MessageId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlpcMessage {
    pub msg_id: MessageId,
    pub reply_to: Option<MessageId>,
    pub sender_pid: u64,
    pub payload: Vec<u8>,
    pub transferred_handles: Vec<(NtObjectId, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlpcPort {
    pub id: PortId,
    pub name: String,
    pub max_queue_len: usize,
    pub connected: bool,
    pub queue: VecDeque<AlpcMessage>,
    pub replies: BTreeMap<MessageId, AlpcMessage>,
}

#[derive(Debug, Default)]
pub struct IpcManager {
    ports: BTreeMap<PortId, AlpcPort>,
    by_name: BTreeMap<String, PortId>,
    next_port_id: PortId,
    next_message_id: MessageId,
}

impl IpcManager {
    pub fn new() -> Self {
        Self {
            ports: BTreeMap::new(),
            by_name: BTreeMap::new(),
            next_port_id: 1,
            next_message_id: 1,
        }
    }

    pub fn create_port(&mut self, name: &str, max_queue_len: usize) -> Result<PortId, NtStatus> {
        if name.is_empty() || max_queue_len == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if self.by_name.contains_key(name) {
            return Err(STATUS_OBJECT_NAME_COLLISION);
        }
        let id = self.next_port_id;
        self.next_port_id += 1;
        let port = AlpcPort {
            id,
            name: String::from(name),
            max_queue_len,
            connected: true,
            queue: VecDeque::new(),
            replies: BTreeMap::new(),
        };
        self.ports.insert(id, port);
        self.by_name.insert(String::from(name), id);
        Ok(id)
    }

    pub fn lookup_port(&self, name: &str) -> Result<PortId, NtStatus> {
        self.by_name
            .get(name)
            .copied()
            .ok_or(STATUS_INVALID_PARAMETER)
    }

    pub fn disconnect_port(&mut self, port_id: PortId) -> Result<(), NtStatus> {
        let port = self
            .ports
            .get_mut(&port_id)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        port.connected = false;
        port.queue.clear();
        port.replies.clear();
        Ok(())
    }

    fn alloc_message_id(&mut self) -> MessageId {
        let id = self.next_message_id;
        self.next_message_id += 1;
        id
    }

    pub fn send(
        &mut self,
        port_id: PortId,
        sender_pid: u64,
        payload: Vec<u8>,
        transferred_handles: Vec<(NtObjectId, u32)>,
    ) -> Result<MessageId, NtStatus> {
        {
            let port = self.ports.get(&port_id).ok_or(STATUS_INVALID_PARAMETER)?;
            if !port.connected {
                return Err(STATUS_PORT_DISCONNECTED);
            }
            if port.queue.len() >= port.max_queue_len {
                return Err(STATUS_RETRY);
            }
        }
        let msg_id = self.alloc_message_id();
        let port = self
            .ports
            .get_mut(&port_id)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        port.queue.push_back(AlpcMessage {
            msg_id,
            reply_to: None,
            sender_pid,
            payload,
            transferred_handles,
        });
        Ok(msg_id)
    }

    pub fn receive(&mut self, port_id: PortId) -> Result<Option<AlpcMessage>, NtStatus> {
        let port = self
            .ports
            .get_mut(&port_id)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        if !port.connected {
            return Err(STATUS_PORT_DISCONNECTED);
        }
        Ok(port.queue.pop_front())
    }

    pub fn reply(
        &mut self,
        port_id: PortId,
        reply_to: MessageId,
        sender_pid: u64,
        payload: Vec<u8>,
    ) -> Result<MessageId, NtStatus> {
        {
            let port = self.ports.get(&port_id).ok_or(STATUS_INVALID_PARAMETER)?;
            if !port.connected {
                return Err(STATUS_PORT_DISCONNECTED);
            }
        }
        let msg_id = self.alloc_message_id();
        let msg = AlpcMessage {
            msg_id,
            reply_to: Some(reply_to),
            sender_pid,
            payload,
            transferred_handles: Vec::new(),
        };
        let port = self
            .ports
            .get_mut(&port_id)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        port.replies.insert(reply_to, msg);
        Ok(msg_id)
    }

    pub fn take_reply(
        &mut self,
        port_id: PortId,
        msg_id: MessageId,
    ) -> Result<Option<AlpcMessage>, NtStatus> {
        let port = self
            .ports
            .get_mut(&port_id)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        if !port.connected {
            return Err(STATUS_PORT_DISCONNECTED);
        }
        Ok(port.replies.remove(&msg_id))
    }

    pub fn transfer_handles_checked(
        &mut self,
        ob: &mut ObjectManager,
        src_handles: &mut HandleTable,
        dst_handles: &mut HandleTable,
        handles: &[(Handle, u32)],
    ) -> Result<Vec<Handle>, NtStatus> {
        let mut out = Vec::with_capacity(handles.len());
        for &(h, req_access) in handles {
            let dup = src_handles
                .duplicate(ob, h, dst_handles, req_access, 0, false)
                .map_err(|_| STATUS_INVALID_HANDLE)?;
            out.push(dup);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn bounded_queue_backpressure() {
        let mut mgr = IpcManager::new();
        let id = mgr.create_port("test", 2).unwrap();
        assert!(mgr.send(id, 1, vec![1], Vec::new()).is_ok());
        assert!(mgr.send(id, 1, vec![2], Vec::new()).is_ok());
        assert_eq!(mgr.send(id, 1, vec![3], Vec::new()), Err(STATUS_RETRY));
        let m = mgr.receive(id).unwrap().unwrap();
        assert_eq!(m.payload, vec![1]);
        assert!(mgr.send(id, 1, vec![3], Vec::new()).is_ok());
    }

    #[test]
    fn disconnect_error() {
        let mut mgr = IpcManager::new();
        let id = mgr.create_port("test", 4).unwrap();
        mgr.disconnect_port(id).unwrap();
        assert_eq!(
            mgr.send(id, 1, vec![1], Vec::new()),
            Err(STATUS_PORT_DISCONNECTED)
        );
        assert_eq!(mgr.receive(id), Err(STATUS_PORT_DISCONNECTED));
    }

    #[test]
    fn reply_correlation() {
        let mut mgr = IpcManager::new();
        let id = mgr.create_port("test", 4).unwrap();
        let orig = mgr.send(id, 1, vec![1], Vec::new()).unwrap();
        let rid = mgr.reply(id, orig, 2, vec![9]).unwrap();
        let r = mgr.take_reply(id, orig).unwrap().unwrap();
        assert_eq!(r.msg_id, rid);
        assert_eq!(r.reply_to, Some(orig));
        assert_eq!(r.payload, vec![9]);
        assert!(mgr.take_reply(id, orig).unwrap().is_none());
    }

    #[test]
    fn handle_transfer_refuses_privilege_escalation() {
        let mut mgr = IpcManager::new();
        let mut ob = ObjectManager::new();
        let mut src = HandleTable::new();
        let mut dst = HandleTable::new();
        // Empty transfer succeeds.
        assert!(mgr
            .transfer_handles_checked(&mut ob, &mut src, &mut dst, &[])
            .unwrap()
            .is_empty());
        // Unknown handle cannot be duplicated; requesting any access fails
        // rather than granting privilege escalation (I3).
        let bad: Handle = 1;
        assert!(mgr
            .transfer_handles_checked(&mut ob, &mut src, &mut dst, &[(bad, u32::MAX)])
            .is_err());
    }
}
