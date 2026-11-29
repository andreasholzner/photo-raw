@wip
Feature: US-26 — Override the classification
  As the owner, I want to set a photo's class myself when the tool sorted it wrongly, so I still
  get the matching edit as a starting point for my own.

  My class is a tag "photoflow|chosen class|<class>" with the class day, night or aurora. It wins
  over the scene brightness and the aurora check (US-7), and the tool skips what it replaces:
  "night" is a night photo without aurora, so no aurora check runs. The tag "photoflow|class|…" stays
  the tool's: it says what the tool made of the photo.

  Rule: My class decides

    Scenario Outline: <situation>
      Given a photo with scene brightness <EV100> whose check render <check>
      And it carries the tag "photoflow|chosen class|<chosen>"
      When the photos are processed
      Then it is a <class> photo
      And <aurora check>

      Examples:
        | situation                         | EV100 | check               | chosen | class  | aurora check                  |
        | A diffuse aurora sorted as night  | -2    | shows no aurora     | aurora | aurora | no aurora check has been made |
        | Moonlight sorted as aurora        | -2    | shows aurora        | night  | night  | no aurora check has been made |
        | A bright night sorted as day      | 9     | shows no aurora     | night  | night  | no aurora check has been made |
        | An unclear photo                  | 5     | shows aurora        | aurora | aurora | no aurora check has been made |
        | A dark day photo sorted as night  | -1    | shows no aurora     | day    | day    | no aurora check has been made |

    Scenario: Two classes at once answer nothing
      Given a photo with scene brightness -2
      And it carries the tags "photoflow|chosen class|day+photoflow|chosen class|aurora"
      When the photos are processed
      Then the open step "choose a photo classification" lists the photo

    Scenario: A photo I chose aurora for belongs to its night
      Given two aurora photos of one night, the tool has edited them in "neutral"
      And a third photo of the night, a night photo without aurora
      When I tag the third photo "photoflow|chosen class|aurora" and start the tool on it
      Then it is an aurora photo with the sky background of "neutral"

  Rule: The question "day or night?" becomes "choose a photo classification"
    An unclear photo asks for its class with the same choice. An earlier answer
    "photoflow|day or night|…" still counts as it did: "day" as the class day, "night" as a night
    photo that is checked for aurora.

    Scenario: An unclear photo becomes a question
      Given a photo with scene brightness 5
      When the photos are processed
      Then the open step "choose a photo classification" lists the photo

    Scenario Outline: An earlier answer still counts
      Given a photo with scene brightness 5 whose check render shows aurora
      And it carries the tag "photoflow|day or night|<answer>"
      When the photos are processed
      Then it is a <class> photo

      Examples:
        | answer | class  |
        | day    | day    |
        | night  | aurora |

  Rule: Changing the class replaces the tool's edit, never mine
    A photo the tool has edited gets the edit of my class in place of its edit; my choices for the
    old class (look, dehaze, sky colour) stay as tags and count again if I change back.

    Scenario: A night edit becomes an aurora edit
      Given a night photo without aurora the tool has edited
      When I tag it "photoflow|chosen class|aurora" and start the tool on it
      Then it has the tool's aurora edit
      And it carries the tag "photoflow|class|aurora" and not "photoflow|class|night"

    Scenario: A day edit becomes a night edit
      Given a day photo the tool has edited
      When I tag it "photoflow|chosen class|night" and start the tool on it
      Then it has the tool's night edit

    Scenario: A photo I edited by hand
      Given a photo I edited by hand
      When I tag it "photoflow|chosen class|aurora" and start the tool on it
      Then its edit is unchanged
      And it carries the tag "photoflow|left alone|edited by hand"

  @darktable-app
  Rule: I choose the class with a button
    The buttons "day", "night" and "aurora" act on the selected photos, like the other buttons of the
    to-do panel (US-14): they tag them with my class, in place of an earlier one, and start the tool
    on them. A button is inactive when it would change nothing: when all selected photos already
    have that class, and for photos edited by hand. The open step "choose a photo classification"
    is answered with the same buttons.

    Scenario: Choosing aurora for a night photo
      Given a folder of three photos
      And the first photo carries the tag "photoflow|class|night"
      When I select the first photo and press "aurora"
      Then the first photo carries the tag "photoflow|chosen class|aurora"
      And the tool has been started on the first photo

    Scenario: A new choice replaces the earlier one
      Given a folder of three photos
      And the first photo carries the tag "photoflow|chosen class|day"
      When I select the first photo and press "night"
      Then the first photo carries the tag "photoflow|chosen class|night" and not "photoflow|chosen class|day"

    Scenario: Answering the question
      Given a folder of three photos
      And the open step "check exposure" lists two of them and "choose a photo classification" the third
      When I choose "choose a photo classification" and press "aurora"
      Then the third photo carries the tag "photoflow|chosen class|aurora"
      And the tool has been started on the third photo

    Scenario Outline: Which class buttons can be pressed: <photo>
      Given a folder of three photos
      And the first photo carries the tags "<tags>"
      When I select the first photo
      Then of the class buttons only "<active>" can be pressed

      Examples:
        | photo                    | tags                                  | active        |
        | A night photo            | photoflow\|class\|night               | day, aurora   |
        | An aurora photo          | photoflow\|class\|aurora              | day, night    |
        | A photo I edited by hand | photoflow\|left alone\|edited by hand |               |

    Scenario: The panel shows a class I chose
      Given a folder of three photos
      And the first photo carries the tags "photoflow|class|aurora+photoflow|chosen class|aurora+photoflow|sky|blue-violet"
      When I select the first photo
      Then the panel shows "selected: aurora (chosen) · violet sky"

  @darktable-app
  Rule: Each row of buttons for the selected photos says which photos it works for
    With more buttons it's no longer obvious which ones apply to a photo; the caption in front of
    a row says it, and so does each of its buttons when I point at it. Rows that work for any
    photo have none.

    Scenario Outline: The row "<buttons>"
      When I look at the to-do panel
      Then the buttons "<buttons>" are in one row after "<caption>"

      Examples:
        | buttons                 | caption        |
        | day, night, aurora      | class:         |
        | AgX, sigmoid            | day photos:    |
        | dehaze on, dehaze off   | day photos:    |
        | neutral sky, violet sky | aurora photos: |
        | day look, my style      | panoramas:     |

    Scenario Outline: Pointing at "<button>"
      When I point at the button "<button>" in the to-do panel
      Then its tooltip says "<tooltip>"

      Examples:
        | button     | tooltip                                              |
        | aurora     | Sorts the selected photos as aurora photos           |
        | sigmoid    | Only for day photos: edits them in sigmoid           |
        | dehaze on  | Only for day photos: adds dehaze                     |
        | violet sky | Only for aurora photos: gives them a blue-violet sky |
        | my style   | Only for panoramas: stitches them again in my style  |

  @darktable-app
  Rule: "process again" forgets my class
    The photo is sorted by the tool again, like before my choice.

    Scenario: Back to the tool's class
      Given a folder of three photos
      And the first photo carries the tag "photoflow|chosen class|aurora"
      When I select the first photo and press "process again"
      Then the first photo doesn't carry the tag "photoflow|chosen class|aurora"
