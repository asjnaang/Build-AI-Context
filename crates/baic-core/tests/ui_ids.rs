//! The graph's `ids` section on small projects, one per platform.

use baic_core::graph;
use baic_core::scan::{scan, ReadMode, ScanOptions};

fn section(files: &[(&str, &str)], with_ids: bool, json: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    for (name, body) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let (files, _) = scan(&root, &ScanOptions::default(), ReadMode::GraphWithIds).unwrap();
    graph::generate_parts(&files, &root, json, with_ids, usize::MAX).concat()
}

fn ids(files: &[(&str, &str)]) -> String {
    let text = section(files, true, false);
    text.split_once("\nids:\n")
        .map_or("", |(_, ids)| ids)
        .trim_end()
        .to_string()
}

#[test]
fn android_layouts_view_binding_and_resource_ids() {
    let found = ids(&[
        (
            "app/src/main/res/layout/fragment_login.xml",
            r#"<LinearLayout xmlns:android="a"
    tools:context=".ui.LoginFragment">
    <!-- <Button android:id="@+id/old" /> -->
    <Button
        android:id="@+id/login_btn"
        android:text="Go" />
    <TextView android:id="@android:id/text1" app:layout_below="@id/login_btn" />
</LinearLayout>
"#,
        ),
        (
            "app/src/main/res/navigation/nav.xml",
            r#"<navigation xmlns:android="a">
    <fragment android:id="@+id/loginScreen" android:name="com.app.ui.LoginFragment" />
</navigation>
"#,
        ),
        (
            "app/src/main/java/LoginFragment.kt",
            r#"package com.app
import com.app.databinding.FragmentLoginBinding

class LoginFragment : Fragment() {
    fun onViewCreated() {
        // R.id.commented
        binding.loginBtn.setOnClickListener { open("R.id.quoted") }
        binding.title.text = "x"
    }
    fun open(x: String) {
        nav.navigate(R.id.loginScreen)
        find(android.R.id.home)
    }
}
"#,
        ),
        (
            "app/src/androidTest/java/LoginTest.java",
            "class LoginTest {\n  void go() { onView(withId(R.id.login_btn)); }\n}\n",
        ),
    ]);
    assert_eq!(
        found,
        "\
loginScreen:
  declared: android app/src/main/res/navigation/nav.xml @2 in LoginFragment > fragment,
  used: android app/src/main/java/LoginFragment.kt @11 in LoginFragment.open,
login_btn:
  declared: android app/src/main/res/layout/fragment_login.xml @5 in LoginFragment > Button,
  used: android app/src/androidTest/java/LoginTest.java @2 in LoginTest,
  used: android app/src/main/java/LoginFragment.kt @7 in LoginFragment.onViewCreated,"
    );
}

#[test]
fn compose_tags_constants_and_run_time_parts() {
    let found = ids(&[
        ("ui/Tags.kt", "object LoginTags {\n    const val SUBMIT = \"login_submit\"\n}\nobject OtherTags {\n    const val SUBMIT = \"other_submit\"\n}\n"),
        ("ui/Login.kt", r#"import ui.LoginTags

private const val TITLE = "login_title"

fun Modifier.testTag(tag: String) = this

@Composable
fun LoginScreen(tag: String, onClick: () -> Unit = {}) {
    Text("Hi", Modifier.testTag(TITLE))
    Button(
        onClick = { onClick() },
        modifier = Modifier.padding(8.dp).testTag(LoginTags.SUBMIT),
    ) { Text("Go") }
    items.forEach { Row(Modifier.testTag("row_$it")) {} }
    Card(Modifier.testTag("card_" + index)) {}
    Box(Modifier.testTag(tag))
}
"#),
        ("test/LoginTest.kt", "class LoginTest {\n    fun submits() {\n        rule.onNodeWithTag(\"login_submit\").performClick()\n        rule.onNode(hasTestTag(OtherTags.SUBMIT))\n    }\n}\n"),
    ]);
    assert_eq!(
        found,
        "\
card_*:
  declared: android ui/Login.kt @15 in LoginScreen > Card = \"card_\" + index,
login_submit:
  declared: android ui/Login.kt @12 in LoginScreen > Button = LoginTags.SUBMIT,
  used: android test/LoginTest.kt @3 in LoginTest.submits,
login_title:
  declared: android ui/Login.kt @9 in LoginScreen > Text = TITLE,
other_submit:
  used: android test/LoginTest.kt @4 in LoginTest.submits = OtherTags.SUBMIT,
row_*:
  declared: android ui/Login.kt @14 in LoginScreen > Row = \"row_$it\",
(set at run time):
  declared: android ui/Login.kt @16 in LoginScreen > Box = tag,"
    );
}

#[test]
fn swiftui_uikit_and_ui_tests() {
    let found = ids(&[
        ("App/LoginView.swift", r#"import SwiftUI
enum A11y {
    static let submit = "login.submit"
}
struct LoginView: View {
    var body: some View {
        Button("Go") { go() }
            .accessibilityIdentifier(A11y.submit)
        ForEach(rows) { row in
            Text(row.name).accessibilityIdentifier("row-\(row.id)")
        }
    }
}
"#),
        ("App/OldController.swift", "class OldController {\n    func viewDidLoad() {\n        nameField.accessibilityIdentifier = \"old.name\"\n        if x.accessibilityIdentifier == \"other\" {}\n    }\n    func make(accessibilityIdentifier: String) {}\n}\n"),
        ("UITests/LoginTests.swift", "import XCTest\nlet app = XCUIApplication()\nclass LoginTests: XCTestCase {\n    func testLogin() {\n        app.buttons[\"login.submit\"].tap()\n        app.staticTexts[\"Welcome\"].tap()\n    }\n}\n"),
    ]);
    assert_eq!(
        found,
        "\
login.submit:
  declared: ios App/LoginView.swift @8 in LoginView = A11y.submit,
  used: ios UITests/LoginTests.swift @5 in LoginTests.testLogin,
old.name:
  declared: ios App/OldController.swift @3 in OldController.viewDidLoad > nameField,
row-*:
  declared: ios App/LoginView.swift @10 in LoginView = \"row-\\(row.id)\","
    );
}

#[test]
fn web_react_native_and_markup() {
    let found = ids(&[
        ("src/ids.ts", "export const IDS = {\n  submit: 'login-submit',\n}\nexport const CANCEL = 'login-cancel'\n"),
        ("src/Login.tsx", r#"import { IDS } from './ids'
import { CANCEL } from './ids'
// data-testid="commented"
export function Login({ id }) {
  return (
    <form id="login-form">
      <p>Don't stop</p>
      <button onClick={() => go()} data-testid={IDS.submit}>Go</button>
      <button data-testid={CANCEL}>No</button>
      <li data-testid={`row-${id}`} id={id} />
      <linearGradient id="paint0" />
    </form>
  )
}
const id = "not-an-attribute"
"#),
        ("src/Login.test.tsx", "test('x', () => {\n  screen.getByTestId('login-submit')\n  page.locator('[data-testid=\"login-cancel\"]')\n})\n"),
        ("app/Home.tsx", "import { View } from 'react-native'\nexport const Home = () => (\n  <View testID=\"home\" />\n)\n"),
        ("web/page.vue", "<template>\n  <a data-cy=\"help\" :data-testid=\"`help-${n}`\">?</a>\n</template>\n"),
    ]);
    assert_eq!(
        found,
        "\
help:
  declared: web web/page.vue @2 in a,
help-*:
  declared: web web/page.vue @2 in a = `help-${n}`,
home:
  declared: react-native app/Home.tsx @3 in Home > View,
login-cancel:
  declared: web src/Login.tsx @9 in Login > button = CANCEL,
  used: web src/Login.test.tsx @3,
login-form:
  declared: web src/Login.tsx @6 in Login > form,
login-submit:
  declared: web src/Login.tsx @8 in Login > button = IDS.submit,
  used: web src/Login.test.tsx @2,
row-*:
  declared: web src/Login.tsx @10 in Login > li = `row-${id}`,"
    );
}

#[test]
fn flutter_keys_and_semantics() {
    let found = ids(&[
        ("lib/login.dart", "class LoginPage extends StatelessWidget {\n  const LoginPage({Key? key}) : super(key: key);\n  Widget build(BuildContext context) {\n    return Column(children: [\n      ElevatedButton(key: const Key('login_submit'), onPressed: go),\n      Semantics(identifier: 'login_title', child: Text('Hi')),\n      ListTile(key: ValueKey(item.id)),\n      ListTile(key: ValueKey('row_$index')),\n    ]);\n  }\n}\n"),
        ("test/login_test.dart", "void main() {\n  tester.tap(find.byKey(const Key('login_submit')));\n}\n"),
    ]);
    assert_eq!(
        found,
        "\
login_submit:
  declared: flutter lib/login.dart @5 in LoginPage.build > ElevatedButton,
  used: flutter test/login_test.dart @2 in main,
login_title:
  declared: flutter lib/login.dart @6 in LoginPage.build > Semantics,
row_*:
  declared: flutter lib/login.dart @8 in LoginPage.build > ListTile = 'row_$index',"
    );
}

#[test]
fn a_name_with_two_values_is_not_guessed() {
    let found = ids(&[
        ("a.kt", "object Tags {\n    const val GO = \"a\"\n}\n"),
        ("b.kt", "object Tags {\n    const val GO = \"b\"\n}\n"),
        (
            "c.kt",
            "fun C() {\n    Box(Modifier.testTag(Tags.GO))\n    Box(Modifier.testTag(GO))\n}\n",
        ),
    ]);
    assert_eq!(
        found,
        "(set at run time):\n  declared: android c.kt @2 in C > Box = Tags.GO,\n  declared: android c.kt @3 in C > Box = GO,"
    );
}

#[test]
fn the_other_sections_stay_and_the_option_leaves_ids_out() {
    let files = [(
        "a.tsx",
        "export function A() { return <b data-testid=\"x\" /> }\n",
    )];
    let with = section(&files, true, false);
    let without = section(&files, false, false);
    assert!(
        with.starts_with(without.trim_end()),
        "{with}\n---\n{without}"
    );
    assert!(!without.contains("ids:"));
    assert!(!section(&[("a.py", "x = 1\n")], true, false).contains("ids:"));

    let json: serde_json::Value = serde_json::from_str(&section(&files, true, true)).unwrap();
    assert_eq!(
        json["ids"],
        serde_json::json!([{"id": "x", "places": [
            {"role": "declared", "platform": "web", "path": "a.tsx", "line": 1, "owner": "A", "element": "b"}
        ]}])
    );
}

#[test]
fn broken_and_odd_source_is_read_without_a_panic() {
    for text in [
        "fun A() { Box(Modifier.testTag(\"",
        "Modifier.testTag(",
        "}}}} Modifier.testTag(\"é",
        "`${`${",
        "<a data-testid=",
        "<a data-testid={",
        "é<é id=\"é\"",
        "\"\\",
        "/* data-testid=",
        "R.id.",
        "accessibilityIdentifier(\"\\(",
        "Key('$",
        "x.testTag(\"a\" + ",
        "<a id='${'",
    ] {
        for name in [
            "a.kt",
            "a.tsx",
            "a.swift",
            "a.dart",
            "a.vue",
            "res/a.xml",
            "a.java",
        ] {
            section(&[(name, text)], true, false);
        }
    }
}

#[test]
fn minified_code_is_passed_over() {
    let line = format!("{}<b data-testid=\"x\">;", "a();".repeat(2000));
    assert_eq!(
        ids(&[("dist.js", &format!("{line}\n")), ("last.js", &line)]),
        ""
    );
}

#[test]
fn a_property_is_not_a_constant_of_another_file() {
    let found = ids(&[
        ("app/User.tsx", "export function User({ user, tag }) {\n  return <a data-testid={user.id} data-cy={tag}>x</a>\n}\n"),
        ("other/fixture.ts", "const user = { id: \"u-123\" }\nexport const tag = \"t-1\"\n"),
        ("app/Box.kt", "const val tag = \"top\"\nfun Card(tag: String) {\n    Box(Modifier.testTag(tag))\n}\n"),
    ]);
    assert_eq!(
        found,
        "(set at run time):\n  declared: android app/Box.kt @3 in Card > Box = tag,\n  declared: web app/User.tsx @2 in User > a = user.id,\n  declared: web app/User.tsx @2 in User > a = tag,"
    );
}

#[test]
fn constants_of_the_same_package_and_module_need_no_import() {
    let found = ids(&[
        ("a/Tags.kt", "package a\nconst val TITLE = \"title\"\nobject Tags {\n    const val GO = \"go\"\n}\n"),
        ("a/Use.kt", "package a\nfun A() {\n    Text(Modifier.testTag(TITLE))\n    Text(Modifier.testTag(Tags.GO))\n}\n"),
        ("b/Use.kt", "package b\nimport a.*\nfun B() {\n    Text(Modifier.testTag(TITLE))\n}\n"),
        ("c/Use.kt", "package c\nfun C() {\n    Text(Modifier.testTag(TITLE))\n}\n"),
        ("s/Ids.swift", "let saveId = \"save\"\n"),
        ("s/View.swift", "class V {\n    func make() {\n        button.accessibilityIdentifier = saveId\n    }\n}\n"),
    ]);
    assert_eq!(
        found,
        "\
go:
  declared: android a/Use.kt @4 in A > Text = Tags.GO,
save:
  declared: ios s/View.swift @3 in V.make > button = saveId,
title:
  declared: android a/Use.kt @3 in A > Text = TITLE,
  declared: android b/Use.kt @4 in B > Text = TITLE,
(set at run time):
  declared: android c/Use.kt @3 in C > Text = TITLE,"
    );
}

#[test]
fn a_greater_than_sign_or_a_link_in_a_tag_hides_nothing() {
    let found = ids(&[
        ("a.vue", "<template>\n  <div v-if=\"n > 0\" data-testid=\"list\"></div>\n</template>\n"),
        ("b.tsx", "export function B() {\n  return <p title=\"a > b\" data-testid=\"p\">See http://x.y <b data-testid=\"q\" /></p>\n}\n"),
        ("res/layout/c.xml", "<TextView android:visibility=\"@{n > 0 ? 1 : 2}\" android:id=\"@+id/amount\" />\n"),
    ]);
    assert_eq!(
        found,
        "\
amount:
  declared: android res/layout/c.xml @1 in TextView,
list:
  declared: web a.vue @2 in div,
p:
  declared: web b.tsx @2 in B > p,
q:
  declared: web b.tsx @2 in B > b,"
    );
}

#[test]
fn view_binding_inside_a_scope_function() {
    let found = ids(&[
        ("res/layout/home.xml", "<Button android:id=\"@+id/pay_now\" />\n<Button android:id=\"@+id/cancel\" />\n"),
        ("Home.kt", "import x.databinding.HomeBinding\nclass Home {\n    fun a() {\n        binding.apply {\n            payNow.setOnClickListener { }\n        }\n        payNow.x()\n    }\n    fun b() {\n        with(binding) { cancel.hide() }\n    }\n}\n"),
    ]);
    assert_eq!(
        found,
        "\
cancel:
  declared: android res/layout/home.xml @2 in Button,
  used: android Home.kt @10 in Home.b,
pay_now:
  declared: android res/layout/home.xml @1 in Button,
  used: android Home.kt @5 in Home.a,"
    );
}

#[test]
fn older_ios_forms_and_objective_c() {
    let found = ids(&[
        ("A.swift", "struct A {\n    var body: some View {\n        Text(\"x\").accessibility(identifier: \"old.style\")\n    }\n}\n"),
        ("B.m", "@implementation B\n- (void)load {\n  self.save.accessibilityIdentifier = @\"objc.save\";\n  [title setAccessibilityIdentifier:@\"objc.title\"];\n}\n@end\n"),
    ]);
    assert_eq!(
        found,
        "\
objc.save:
  declared: ios B.m @3 in save,
objc.title:
  declared: ios B.m @4 in title,
old.style:
  declared: ios A.swift @3 in A,"
    );
}

#[test]
fn react_native_tests_and_wrapped_finders() {
    let found = ids(&[
        ("a.test.tsx", "import { render } from '@testing-library/react-native'\nscreen.getByTestId('home')\n"),
        ("Home.tsx", "import { Card } from './Card'\nexport const Home = () => (\n  <Card testID=\"home\" />\n)\n"),
        ("t.dart", "void main() {\n  tester.tap(find.byKey(\n    const Key('save'),\n  ));\n}\n"),
    ]);
    assert_eq!(
        found,
        "\
home:
  declared: react-native Home.tsx @3 in Home > Card,
  used: react-native a.test.tsx @2,
save:
  used: flutter t.dart @3 in main,"
    );
}
