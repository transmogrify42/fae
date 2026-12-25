//! Calls between the people in a desktop.

use crate::messages_capnp::{caller, filmed, in_call, may_call};
use capnp::Error;

/// What someone does in the call. By default, nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InCall {
    pub is_in: bool,
    /// Then nothing from their microphone is sent.
    pub is_muted: bool,
    pub has_camera: bool,
}

/// What someone may do in calls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MayCall {
    pub joins: bool,
    pub shows_camera: bool,
}

/// Someone who is in the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller {
    /// As in [`crate::Person`].
    pub person: u64,
    pub is_muted: bool,
    pub has_camera: bool,
    /// Something can be heard from them now.
    pub is_talking: bool,
}

/// A picture from someone's camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filmed<'a> {
    /// One more than the last.
    pub number: u64,
    /// It doesn't need the one before.
    pub is_whole: bool,
    /// H.264 with start codes, in 4:2:0.
    pub data: &'a [u8],
}

impl InCall {
    pub(crate) fn read(from: in_call::Reader) -> Self {
        Self {
            is_in: from.get_is_in(),
            is_muted: from.get_is_muted(),
            has_camera: from.get_has_camera(),
        }
    }

    pub(crate) fn write(self, mut to: in_call::Builder) {
        to.set_is_in(self.is_in);
        to.set_is_muted(self.is_muted);
        to.set_has_camera(self.has_camera);
    }
}

impl MayCall {
    pub(crate) fn read(from: may_call::Reader) -> Self {
        Self {
            joins: from.get_joins(),
            shows_camera: from.get_shows_camera(),
        }
    }

    pub(crate) fn write(self, mut to: may_call::Builder) {
        to.set_joins(self.joins);
        to.set_shows_camera(self.shows_camera);
    }
}

impl Caller {
    pub(crate) fn read(from: caller::Reader) -> Self {
        Self {
            person: from.get_person(),
            is_muted: from.get_is_muted(),
            has_camera: from.get_has_camera(),
            is_talking: from.get_is_talking(),
        }
    }

    pub(crate) fn write(self, mut to: caller::Builder) {
        to.set_person(self.person);
        to.set_is_muted(self.is_muted);
        to.set_has_camera(self.has_camera);
        to.set_is_talking(self.is_talking);
    }
}

impl<'a> Filmed<'a> {
    pub(crate) fn read(from: filmed::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            number: from.get_number(),
            is_whole: from.get_is_whole(),
            data: from.get_data()?,
        })
    }

    pub(crate) fn write(self, mut to: filmed::Builder) {
        to.set_number(self.number);
        to.set_is_whole(self.is_whole);
        to.set_data(self.data);
    }
}
