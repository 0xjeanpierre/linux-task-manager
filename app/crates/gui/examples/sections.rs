//! Teste mínimo: cabeçalhos de seção numa ColumnView (GTK 4.14).
use gtk::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id("dev.test.Sections").build();
    app.connect_activate(|app| {
        let variant = std::env::var("VARIANT").unwrap_or_default();
        let list = gtk::StringList::new(if variant == "empty" { &[] } else { &["a1", "a2", "b1", "b2", "c1"] });
        let sorter = gtk::CustomSorter::new(|a, b| {
            let f = |o: &glib::Object| o.downcast_ref::<gtk::StringObject>().unwrap().string().chars().next();
            f(a).cmp(&f(b)).into()
        });
        let sort = gtk::SortListModel::new(Some(list.clone()), None::<gtk::Sorter>);
        sort.set_section_sorter(Some(&sorter));
        let sel = gtk::NoSelection::new(Some(sort));
        let view = gtk::ColumnView::new(Some(sel));
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(|_, o| o.downcast_ref::<gtk::ColumnViewCell>().unwrap().set_child(Some(&gtk::Label::new(None))));
        f.connect_bind(|_, o| {
            let c = o.downcast_ref::<gtk::ColumnViewCell>().unwrap();
            c.child().and_downcast::<gtk::Label>().unwrap().set_label(&c.item().and_downcast::<gtk::StringObject>().unwrap().string());
        });
        view.append_column(&gtk::ColumnViewColumn::new(Some("Nome"), Some(f)));
        let h = gtk::SignalListItemFactory::new();
        h.connect_setup(|_, o| o.downcast_ref::<gtk::ListHeader>().unwrap().set_child(Some(&gtk::Label::new(None))));
        h.connect_bind(|_, o| {
            let hd = o.downcast_ref::<gtk::ListHeader>().unwrap();
            let s = hd.item().and_downcast::<gtk::StringObject>().unwrap().string();
            hd.child().and_downcast::<gtk::Label>().unwrap().set_label(&format!("== seção {} ==", &s[..1]));
        });
        view.set_header_factory(Some(&h));
        if variant == "empty" {
            let l = list.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
                l.splice(0, 0, &["a1", "a2", "b1", "b2", "c1"]);
            });
        }
        let w = gtk::ApplicationWindow::builder()
            .application(app)
            .title("sections-test")
            .default_width(300)
            .default_height(300)
            .child(&view)
            .build();
        w.present();
        let _ = gio::Cancellable::NONE;
    });
    app.run_with_args::<&str>(&[])
}
