//! L'événement Apple « ouvrir des documents » (`aevt`/`odoc`).
//!
//! winit occupe déjà le délégué de l'application, d'où AppKit tire d'habitude cet événement. On
//! s'inscrit donc auprès du gestionnaire d'événements, au moment que recommande Apple : à la fin du
//! démarrage. Plus tôt, AppKit remettrait son propre destinataire ; plus tard, l'événement du
//! double-clic serait déjà passé.

#![allow(unsafe_code)]

use crate::OpenedFiles;
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
    sel,
};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, ns_string,
};
use std::path::PathBuf;

const CORE_EVENTS: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const FILE_URL: u32 = u32::from_be_bytes(*b"furl");

define_class!(
    // SAFETY: `NSObject` n'impose rien à ses sous-classes, et celle-ci n'a pas de `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "ArchiBaldOpenedFiles"]
    #[ivars = OpenedFiles]
    struct Listener;

    // SAFETY: `NSObjectProtocol` n'a pas de condition à remplir.
    unsafe impl NSObjectProtocol for Listener {}

    impl Listener {
        // SAFETY: la signature est celle d'un observateur de notifications.
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn application_will_finish_launching(&self, _: &NSNotification) {
            // SAFETY: `self` a la méthode nommée, dont la signature est celle attendue, et il n'est
            // jamais libéré (voir `listen`).
            unsafe {
                NSAppleEventManager::sharedAppleEventManager()
                    .setEventHandler_andSelector_forEventClass_andEventID(
                        self,
                        sel!(openDocuments:withReply:),
                        CORE_EVENTS,
                        OPEN_DOCUMENTS,
                    );
            }
        }

        // SAFETY: la signature est celle d'un destinataire d'événements Apple.
        #[unsafe(method(openDocuments:withReply:))]
        fn open_documents(&self, event: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
            for file in files_of(event) {
                self.ivars().push(file);
            }
        }
    }
);

/// Les fichiers d'un événement : une liste, ou un seul.
fn files_of(event: &NSAppleEventDescriptor) -> Vec<PathBuf> {
    let Some(object) = event.paramDescriptorForKeyword(DIRECT_OBJECT) else {
        return Vec::new();
    };
    let path = |item: Retained<NSAppleEventDescriptor>| {
        let item = item.coerceToDescriptorType(FILE_URL)?;
        // Pas `to_file_path`, qui décompose les accents : le même projet, choisi dans la fenêtre
        // « Ouvrir », aurait un autre nom.
        Some(PathBuf::from(item.fileURLValue()?.path()?.to_string()))
    };
    match object.numberOfItems() {
        0 => path(object).into_iter().collect(),
        // Les listes d'Apple commencent à 1.
        count => (1..=count)
            .filter_map(|i| object.descriptorAtIndex(i).and_then(path))
            .collect(),
    }
}

pub fn listen(files: OpenedFiles) {
    let listener = Listener::alloc().set_ivars(files);
    // SAFETY: `init` de `NSObject` rend l'objet qu'on lui confie.
    let listener: Retained<Listener> = unsafe { msg_send![super(listener), init] };
    // SAFETY: la méthode nommée existe et prend une notification. Le nom est la valeur de
    // `NSApplicationWillFinishLaunchingNotification`, écrite ici pour ne pas dépendre d'AppKit.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &listener,
            sel!(applicationWillFinishLaunching:),
            Some(ns_string!("NSApplicationWillFinishLaunchingNotification")),
            None,
        );
    }
    // Le gestionnaire d'événements ne le retient pas ; il doit vivre autant que l'application.
    std::mem::forget(listener);
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSURL;

    fn event(object: &NSAppleEventDescriptor) -> Retained<NSAppleEventDescriptor> {
        let event = NSAppleEventDescriptor::recordDescriptor();
        event.setDescriptor_forKeyword(object, DIRECT_OBJECT);
        event
    }

    fn file(path: &str) -> Retained<NSAppleEventDescriptor> {
        let url = NSURL::from_file_path(path).unwrap();
        NSAppleEventDescriptor::descriptorWithFileURL(&url)
    }

    #[test]
    fn a_single_file_or_a_list_is_read() {
        let one = file("/tmp/L'été & co.archibald");
        assert_eq!(
            files_of(&event(&one)),
            ["/tmp/L'été & co.archibald"].map(PathBuf::from)
        );

        let list = NSAppleEventDescriptor::listDescriptor();
        for (i, path) in (1..).zip(["/tmp/a.archibald", "/tmp/b.archibald"]) {
            list.insertDescriptor_atIndex(&file(path), i);
        }
        let expected = ["/tmp/a.archibald", "/tmp/b.archibald"].map(PathBuf::from);
        assert_eq!(files_of(&event(&list)), expected);
    }

    #[test]
    fn an_event_without_files_opens_nothing() {
        let empty = NSAppleEventDescriptor::recordDescriptor();
        assert!(files_of(&empty).is_empty());
        let number = NSAppleEventDescriptor::descriptorWithInt32(7);
        assert!(files_of(&event(&number)).is_empty());
    }
}
