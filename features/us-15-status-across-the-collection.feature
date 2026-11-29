Feature: US-15 — Status across the collection
  As the owner, I see in darktable which other film rolls still have open steps, so nothing is
  forgotten between editing sessions.

  I work on one film roll at a time; the to-do panel shows its open steps (US-14). Below them, the
  panel lists the other film rolls with open steps, with the number of their open steps and of
  the photos these list, oldest film roll first.

  @darktable-app
  Rule: The panel lists the other film rolls with open steps

    Background:
      Given a first film roll whose open step "check exposure" lists two photos and "choose a photo classification" one
      And a second film roll whose open step "panorama sets to confirm" lists one photo
      And a third film roll without open steps

    Scenario: Other film rolls with their steps and photos
      When I look at the to-do panel on the third film roll
      Then it lists the first film roll with 2 steps and 3 photos
      And it lists the second film roll with 1 step and 1 photo
      And it doesn't list the third film roll

    Scenario: The film roll on screen isn't listed again
      When I look at the to-do panel on the first film roll
      Then it lists the second film roll with 1 step and 1 photo
      And it doesn't list the first film roll

    Scenario: Clicking a film roll opens it
      When I look at the to-do panel on the third film roll
      And I click the first film roll in the list
      Then darktable shows the first film roll
      And the to-do panel lists "check exposure" with 2 photos and "choose a photo classification" with 1 photo
      And it doesn't list the first film roll
