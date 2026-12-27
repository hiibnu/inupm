"""What the stages of `tasks.py` do with projects and tasks in an application."""

import json

from chat_stage import Person, Stage, label, until

PANEL = "id:task-details"


class Worker(Person):
    """Someone who works on tasks."""

    # The title of the task in the panel.
    on = None

    def bring(self, selector):
        """Scrolls the panel of a task until something in it can be clicked."""
        for _ in range(60):
            view = self.one(PANEL)["bounds"]
            top, bottom = view["y"], view["y"] + view["height"]
            found = self.tell(f"find {selector}")
            step = -200
            if found.get("count"):
                its = found["elements"][0]["bounds"]
                above, below = its["y"], its["y"] + its["height"]
                if above >= top and below <= bottom:
                    return
                step = top + 40 - above if above < top else bottom - 40 - below
            self.do(f"scroll {PANEL} 0 {max(-300, min(300, int(step)))}")
            self.rest(60)
        raise RuntimeError(f"{self.name}: {selector} never comes into sight")

    def press_in(self, selector):
        """Something in the panel, wherever it is."""
        self.bring(selector)
        self.press(selector)

    def add_in(self, key, *lines):
        """Lines into a field of the panel that takes one after another."""
        field = f"role:textinput {self.say_word(key)}"
        self.bring(field)
        self.do(f"click {field}")
        for line in lines:
            self.write(line)
            self.rest(120)

    def right(self, selector):
        self.do(f"click {selector} right")
        self.rest()

    def pick(self, words):
        """An entry with words that are no part of the interface."""
        self.press(f"role:menuitem {label(words)}")

    def undo(self, name):
        """The newest of the notifications that offer it."""
        until(lambda: self.tell(f"click id:{name} nth=0").get("ok"), f"{name} at {self.name}")
        self.rest()

    def layout(self, name):
        self.press(f"id:layout-{name}")
        self.rest(400)

    def make(self, title):
        """A task in the project on the screen."""
        self.press("id:new-task-button")
        self.do(f"type {title}")
        self.do("key enter")
        self.rest()

    def panel(self, title):
        """Opens a task from the list."""
        self.until_row(title)
        self.open_task(title)

    def close_panel(self):
        self.press("id:close-panel")

    def comment(self, words):
        """Writes below the open task."""
        self.do("click id:composer")
        self.write(words)

    def seen(self):
        """Everything the interface says that has a name, for looking what is
        not there."""
        roles = ("button", "listboxoption", "menuitem", "checkbox", "tab", "alert", "group")
        return " ".join(it["label"] or "" for role in roles
                        for it in self.tell(f"find role:{role}").get("elements", []))

    def holds(self, words):
        """Whether the words are anywhere in what this computer keeps."""
        return words in json.dumps(self.copy(), ensure_ascii=False)


class Work(Stage):
    person_kind = Worker

    def task(self, title):
        """The ID of a task, when it is on the server."""
        look = f"SELECT id FROM tasks WHERE title = $q${title}$q$ AND deleted_at IS NULL"
        return int(until(lambda: self.sql(f"{look} ORDER BY id DESC LIMIT 1"),
                         f"the task {title!r}"))
