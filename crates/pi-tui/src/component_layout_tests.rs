use super::*;

#[test]
fn component_clear_releases_layout_children() {
    let child = component(Container::new());
    let mut parent = Container::new();
    parent.add_child(child.clone());
    parent.render_children_chunks(40, &mut LineChunks::new());
    parent.clear();
    assert!(parent.child_lines().is_none());
    assert_eq!(Rc::strong_count(&child), 1);
}

struct Row(usize);

impl Component for Row {
    fn render(&mut self, _: usize) -> Vec<String> {
        vec!["row".to_string(); self.0]
    }

    fn handle_mouse(&mut self, _: &TuiMouseEvent) -> Option<MouseResponse> {
        Some(MouseResponse::Handled(TuiMouseEventResult::handled()))
    }
}

fn hit(container: &mut Container, width: i32, y: i32) -> TuiMouseDispatchTarget {
    let event = TuiMouseEvent {
        kind: TuiMouseEventType::Click,
        button: TuiMouseButton::Left,
        x: 0,
        y,
        screen_x: 0,
        screen_y: y,
        width,
        height: 10,
        shift: false,
        alt: false,
        ctrl: false,
        wheel_delta: None,
        click_count: Some(1),
    };
    let Some(MouseResponse::Forwarded(hit)) = container.handle_mouse(&event) else { panic!("missed y={y}") };
    hit.target
}

#[test]
fn mouse_targets_follow_painted_identity_and_height() {
    let mut container = Container::new();
    let a = component(Row(2));
    let b = component(Row(1));
    let c = component(Row(3));
    container.children = vec![a.clone(), component(Row(0)), b.clone()];
    container.render(40);
    container.children.swap(0, 2);
    container.children[2] = c.clone();
    assert!(same_component(&hit(&mut container, 40, 0).component, &(a.clone() as ComponentRef)));
    assert_eq!(hit(&mut container, 40, 2).origin_y, 2);
    container.render(40);
    assert_eq!(Rc::strong_count(&a), 1);
    assert!(same_component(&hit(&mut container, 40, 0).component, &(b.clone() as ComponentRef)));
    let target = hit(&mut container, 40, 1);
    assert_eq!((target.origin_y, target.height), (1, 3));
    drop(target);
    b.borrow_mut().0 = 4;
    container.render_children_with(20, |row| row.render(20).len());
    let target = hit(&mut container, 20, 4);
    assert_eq!((target.origin_y, target.height, target.width), (4, 3, 20));
    drop(target);
    container.children.truncate(1);
    assert_eq!(hit(&mut container, 20, 4).origin_y, 4);
    container.render(20);
    assert_eq!(Rc::strong_count(&c), 1);
    container.clear();
    assert_eq!(Rc::strong_count(&b), 1);
}

#[test]
fn cached_heights_keep_the_painted_mouse_targets() {
    let mut container = Container::new();
    let first: ComponentRef = component(Row(1));
    let second: ComponentRef = component(Row(1));
    container.children = vec![first.clone(), second.clone()];
    container.render_children_chunks(40, &mut LineChunks::new());
    let borrowed = first.borrow_mut();
    container.render_child_refs(20, |child| if same_component(child, &first) { 3 } else { 2 });
    drop(borrowed);
    assert!(container.child_lines().is_none());
    container.children.swap(0, 1);
    let target = hit(&mut container, 20, 4);
    assert!(same_component(&target.component, &second));
    assert_eq!((target.origin_y, target.height, target.width), (3, 2, 20));
    container.render_child_refs(20, |_| 2);
    assert!(same_component(&hit(&mut container, 20, 3).component, &first));
}

#[test]
fn mouse_targets_and_anchors_share_nested_chunk_heights() {
    struct Shared(LineChunks);
    impl Component for Shared {
        fn render(&mut self, _: usize) -> Vec<String> {
            flatten_chunks(self.0.clone())
        }

        fn render_chunks(&mut self, _: usize, out: &mut LineChunks) {
            out.extend_from_slice(&self.0);
        }
    }

    let lines = |height| Rc::new(vec![String::new(); height]);
    let prefix = component(Shared(vec![lines(1)]));
    let leaf = component(Shared(vec![lines(0), lines(2), lines(1)]));
    let nested = component(Container::new());
    nested.borrow_mut().add_child(leaf.clone());
    let tail: ComponentRef = component(Row(1));
    let mut container = Container::new();
    container.children = vec![prefix.clone(), nested.clone(), tail.clone()];
    let mut paint = |width, tail_y: usize| {
        let mut out = vec![lines(2)];
        container.render_children_chunks(width, &mut out);
        let rendered = container.child_lines().unwrap();
        assert_eq!(rendered.height(), chunks_len(&out[1..]));
        assert_eq!(rendered.height(), tail_y + 1);
        let target = hit(&mut container, width as i32, tail_y as i32);
        assert!(same_component(&target.component, &tail));
        assert_eq!((target.origin_y, target.height), (tail_y as i32, 1));
        rendered
    };

    let anchor = paint(40, 4).anchor_at(4).unwrap();
    let previous = nested.borrow().child_lines().unwrap();
    assert_eq!(paint(40, 4).row_of(&anchor), Some(4));
    prefix.borrow_mut().0.clear();
    assert_eq!(paint(40, 3).row_of(&anchor), Some(3));
    assert!(Rc::ptr_eq(&previous, &nested.borrow().child_lines().unwrap()));
    leaf.borrow_mut().0[1] = lines(0);
    assert_eq!(paint(40, 1).row_of(&anchor), Some(1));
    assert!(!Rc::ptr_eq(&previous, &nested.borrow().child_lines().unwrap()));
    assert_eq!(paint(20, 1).row_of(&anchor), Some(1));
}

#[test]
fn flat_render_updates_mouse_targets_without_nested_anchors() {
    let mut container = Container::new();
    let old = component(Row(2));
    container.add_child(old.clone());
    let mut chunks = LineChunks::new();
    container.render_children_chunks(40, &mut chunks);
    assert!(container.child_lines().is_some());
    container.children = vec![component(Row(1))];
    container.render_children_flat(40, &mut chunks);
    assert_eq!(chunks_len(&chunks), 3);
    assert!(container.child_lines().is_none());
    assert_eq!(hit(&mut container, 40, 0).height, 1);
    assert_eq!(Rc::strong_count(&old), 1);
}
