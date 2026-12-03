//! School-scoped authority for publishing annual rosters.
use crate::identity::{Principal, Role};
use crate::roster::{ClassLabel, ClassRoster, RosterError, RosterScope, SchoolRosters};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct SchoolAdministrators {
    by_school: BTreeMap<String, BTreeSet<String>>,
}

impl SchoolAdministrators {
    /// Replace the current grants for one school from trusted service storage.
    /// An empty list revokes all grants in this school.
    pub fn set_admins<'a>(
        &mut self,
        school_id: &str,
        teacher_ids: impl IntoIterator<Item = &'a str>,
    ) {
        self.by_school.insert(
            school_id.to_owned(),
            teacher_ids.into_iter().map(str::to_owned).collect(),
        );
    }

    pub fn can_administer(&self, teacher: &Principal, school_id: &str) -> bool {
        teacher.role() == Role::Teacher
            && self
                .by_school
                .get(school_id)
                .is_some_and(|ids| ids.contains(teacher.id()))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum AdministrationError {
    SchoolAccessDenied,
}

pub struct RosterAdministration<'a> {
    rosters: &'a mut SchoolRosters,
    scope: &'a RosterScope,
}

impl SchoolRosters {
    /// The actor, grant snapshot and scope stay borrowed for this operation.
    pub fn administer<'a>(
        &'a mut self,
        teacher: &'a Principal,
        grants: &'a SchoolAdministrators,
        scope: &'a RosterScope,
    ) -> Result<RosterAdministration<'a>, AdministrationError> {
        if !grants.can_administer(teacher, &scope.school_id) {
            return Err(AdministrationError::SchoolAccessDenied);
        }
        Ok(RosterAdministration {
            rosters: self,
            scope,
        })
    }
}

impl RosterAdministration<'_> {
    pub fn initialize(self, classes: Vec<ClassRoster>) -> Result<(), RosterError> {
        self.rosters.initialize(self.scope.clone(), classes)
    }

    pub fn regroup(self, classes: Vec<ClassRoster>) -> Result<(), RosterError> {
        self.rosters.regroup(self.scope, classes)
    }

    pub fn promote(
        self,
        teachers: BTreeMap<ClassLabel, BTreeSet<String>>,
    ) -> Result<(), RosterError> {
        self.rosters.promote(self.scope, teachers)
    }
}
